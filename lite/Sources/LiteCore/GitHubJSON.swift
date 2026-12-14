import Foundation

/// Reads GitHub's REST answers.
public enum GitHubJSON {
    static func decode<T: Decodable>(_ type: T.Type, _ data: Data) throws -> T {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .iso8601
        return try decoder.decode(type, from: data)
    }

    struct User: Decodable {
        var login: String
        var avatarUrl: String?
        var type: String?
        var person: Person { Person(login, avatar: avatarUrl.flatMap(URL.init(string:)), isBot: type == "Bot") }
    }

    /// Accounts that were deleted come as null.
    static func person(_ user: User?) -> Person { user?.person ?? Person("ghost") }

    public struct Found: Sendable {
        public var subjects: [Subject]
        public var total: Int
        /// GitHub ran out of time, so some results may be missing.
        public var isPartial: Bool
    }

    public static func search(_ data: Data, me: String) throws -> Found {
        struct Item: Decodable {
            struct Pull: Decodable {}
            var number: Int
            var title: String
            var user: User?
            var htmlUrl: URL
            var repositoryUrl: String
            var createdAt: Date
            var updatedAt: Date
            var body: String?
            var pullRequest: Pull?
        }
        struct Answer: Decodable {
            var totalCount: Int
            var incompleteResults: Bool
            var items: [Item]
        }
        let answer = try decode(Answer.self, data)
        let subjects = answer.items.compactMap { item -> Subject? in
            guard let repo = repo(inAPI: item.repositoryUrl) else { return nil }
            return Subject(
                key: Key(repo, item.number), title: item.title, author: person(item.user), url: item.htmlUrl,
                isPull: item.pullRequest != nil, createdAt: item.createdAt, updatedAt: item.updatedAt,
                mentionsMe: mentions(me, in: item.body ?? ""))
        }
        return Found(subjects: subjects, total: answer.totalCount, isPartial: answer.incompleteResults)
    }

    /// Comments on the conversation or on lines: the two lists look alike.
    public static func comments(_ data: Data, me: String) throws -> [Note] {
        struct Item: Decodable {
            var id: Int
            var user: User?
            var body: String?
            var htmlUrl: URL
            var createdAt: Date
        }
        return try decode([Item].self, data).map {
            Note(id: "c\($0.id)", author: person($0.user), at: $0.createdAt, url: $0.htmlUrl, mentionsMe: mentions(me, in: $0.body ?? ""))
        }
    }

    /// Your reviews, other people's reviews, and those of them that say something.
    public static func reviews(_ data: Data, me: String) throws -> (mine: [MyReview], others: [Review], notes: [Note]) {
        struct Item: Decodable {
            var id: Int
            var user: User?
            var body: String?
            var state: String
            var htmlUrl: URL
            /// Missing on a review that is not submitted yet.
            var submittedAt: Date?
        }
        var mine: [MyReview] = []
        var others: [Review] = []
        var notes: [Note] = []
        for item in try decode([Item].self, data) {
            guard let at = item.submittedAt else { continue }
            let author = person(item.user)
            let verdict: Verdict = switch item.state {
            case "APPROVED": .approved
            case "CHANGES_REQUESTED": .changesRequested
            case "DISMISSED": .dismissed
            default: .commented
            }
            if author.isSame(as: me) {
                mine.append(MyReview(verdict, at: at))
                continue
            }
            others.append(Review(id: "r\(item.id)", author: author, verdict: verdict, at: at, url: item.htmlUrl))
            if let body = item.body, !body.isEmpty {
                notes.append(Note(id: "r\(item.id)", author: author, at: at, url: item.htmlUrl, mentionsMe: mentions(me, in: body)))
            }
        }
        return (mine, others, notes)
    }

    /// Where a PR stands, without its checks.
    public static func state(_ data: Data) throws -> PullState {
        struct Branch: Decodable {
            var ref: String
            var sha: String
        }
        struct Team: Decodable { var slug: String }
        struct Pull: Decodable {
            var draft: Bool?
            var head: Branch
            var base: Branch
            var mergeableState: String?
            var requestedReviewers: [User]?
            var requestedTeams: [Team]?
        }
        let pull = try decode(Pull.self, data)
        let merge: PullState.Merge = switch pull.mergeableState {
        case "clean", "has_hooks": .ready
        case "dirty": .conflicts
        // GitHub works it out after the first question, and again after every merge.
        case "unknown", nil: .unknown
        default: .blocked
        }
        return PullState(
            isDraft: pull.draft ?? false, head: pull.head.sha, base: pull.base.ref,
            asked: (pull.requestedReviewers ?? []).map(\.login) + (pull.requestedTeams ?? []).map(\.slug), merge: merge)
    }

    /// The CI runs of a commit, such as those of GitHub Actions: one result for each whole run, not for its jobs.
    public static func checkSuites(_ data: Data) throws -> [PullState.Checks] {
        struct App: Decodable { var slug: String? }
        struct Suite: Decodable {
            var status: String?
            var conclusion: String?
            var latestCheckRunsCount: Int
            var app: App?
        }
        struct Answer: Decodable { var checkSuites: [Suite] }
        return try decode(Answer.self, data).checkSuites.compactMap { suite in
            guard suite.status == "completed" else {
                // GitHub opens a suite for every installed app. Those that never report anything stay queued forever.
                return suite.latestCheckRunsCount > 0 || suite.app?.slug == "github-actions" ? .running : nil
            }
            return ["failure", "timed_out", "startup_failure"].contains(suite.conclusion ?? "") ? .failed : .passed
        }
    }

    /// The older kind of checks, which some services still report.
    public static func statuses(_ data: Data) throws -> [PullState.Checks] {
        struct Status: Decodable { var state: String }
        struct Answer: Decodable { var statuses: [Status] }
        return try decode(Answer.self, data).statuses.map { $0.state == "success" ? .passed : $0.state == "pending" ? .running : .failed }
    }

    public static func pulls(_ data: Data) throws -> [PullRef] {
        struct Branch: Decodable {
            struct Repo: Decodable { var fullName: String }
            var ref: String
            var repo: Repo?
        }
        struct Stack: Decodable { var number: Int }
        struct Item: Decodable {
            var number: Int
            var base: Branch
            var head: Branch
            var stack: Stack?
        }
        return try decode([Item].self, data).map {
            PullRef($0.number, base: $0.base.ref, head: $0.head.repo?.fullName == $0.base.repo?.fullName ? $0.head.ref : nil, stack: $0.stack?.number)
        }
    }

    /// When you last read each PR or issue on GitHub.
    public static func readTimes(_ data: Data) throws -> [Key: Date] {
        struct Item: Decodable {
            struct About: Decodable { var url: String? }
            struct Repo: Decodable { var fullName: String }
            var unread: Bool
            var lastReadAt: Date?
            var subject: About
            var repository: Repo
        }
        var times: [Key: Date] = [:]
        for item in try decode([Item].self, data) {
            guard !item.unread, let at = item.lastReadAt, let url = item.subject.url, url.contains("/pulls/") || url.contains("/issues/"),
                let number = url.split(separator: "/").last.flatMap({ Int($0) })
            else { continue }
            times[Key(item.repository.fullName, number)] = at
        }
        return times
    }

    public static func login(_ data: Data) throws -> String { try decode(User.self, data).login }

    static func repo(inAPI url: String) -> String? {
        let parts = url.split(separator: "/")
        return parts.count > 2 ? parts.suffix(2).joined(separator: "/") : nil
    }
}

/// Whether Markdown text mentions `login`. Code and quoted lines do not count: a quote repeats
/// what someone said before.
public func mentions(_ login: String, in markdown: String) -> Bool {
    let name = "@" + login.lowercased()
    guard markdown.lowercased().contains(name) else { return false }
    var fence: Substring?
    for raw in markdown.lowercased().split(whereSeparator: \.isNewline) {
        let line = raw.drop { $0 == " " || $0 == "\t" }
        if let open = fence {
            if line.hasPrefix(open) { fence = nil }
            continue
        }
        if line.hasPrefix("```") || line.hasPrefix("~~~") { fence = line.prefix(3); continue }
        if line.hasPrefix(">") { continue }
        // With an odd number of backticks the last one opens nothing.
        let parts = line.split(separator: "`", omittingEmptySubsequences: false)
        for (i, part) in parts.enumerated() where i % 2 == 0 || i == parts.count - 1 {
            if hasWord(name, in: part) { return true }
        }
    }
    return false
}

private func hasWord(_ name: String, in text: Substring) -> Bool {
    let joins: (Character) -> Bool = { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
    var rest = text
    while let hit = rest.range(of: name) {
        let before = hit.lowerBound == text.startIndex ? nil : text[text.index(before: hit.lowerBound)]
        let after = hit.upperBound == text.endIndex ? nil : text[hit.upperBound]
        // "me@login.com" is an address, "@login/team" a team.
        if !(before.map { joins($0) || $0 == "/" } ?? false), !(after.map { joins($0) || $0 == "/" } ?? false) { return true }
        rest = text[hit.upperBound...]
    }
    return false
}
