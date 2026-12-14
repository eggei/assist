import Foundation

/// Someone else's review of your PR.
public struct Review: Hashable, Codable, Sendable {
    public var id: String
    public var author: Person
    public var verdict: Verdict
    public var at: Date
    public var url: URL

    public init(id: String, author: Person, verdict: Verdict, at: Date, url: URL) {
        self.id = id
        self.author = author
        self.verdict = verdict
        self.at = at
        self.url = url
    }
}

/// What GitHub says about an open PR of yours, besides its comments and reviews.
public struct PullState: Hashable, Codable, Sendable {
    public enum Merge: String, Codable, Sendable { case unknown, ready, conflicts, blocked }
    public enum Checks: Int, Codable, Sendable {
        case none, passed, running, failed

        /// The result of all CI runs together. Nothing has failed while one of them is still going.
        public static func verdict(_ all: [Checks]) -> Checks {
            [.running, .failed, .passed].first(where: all.contains) ?? .none
        }
    }

    public var isDraft: Bool
    /// The latest commit.
    public var head: String
    /// The branch it merges into.
    public var base: String
    /// The people and teams whose review is asked for.
    public var asked: [String]
    public var merge: Merge
    public var checks: Checks

    public init(isDraft: Bool = false, head: String, base: String = "main", asked: [String] = [], merge: Merge = .unknown, checks: Checks = .none) {
        self.isDraft = isDraft
        self.head = head
        self.base = base
        self.asked = asked
        self.merge = merge
        self.checks = checks
    }

    /// What needs work without anyone saying so. Failed checks are told by commit: a push starts over.
    var problems: Set<String> {
        var found: Set<String> = []
        if checks == .failed { found.insert("checks \(head)") }
        if merge == .conflicts { found.insert("conflicts") }
        return found
    }
}

public enum Tone: Sendable { case good, bad, calm }

/// Where a PR of yours stands.
public enum Standing: Hashable, Sendable {
    case draft, ready, approved, changesRequested, checksFailed, checksRunning, unasked
    case conflicts(String)
    case waiting([String])

    public var text: String {
        switch self {
        case .draft: "Draft"
        case .ready: "Ready to merge"
        case .approved: "Approved"
        case .changesRequested: "Changes requested"
        case .checksFailed: "Checks failed"
        case .checksRunning: "Checks running"
        case .unasked: "No reviewer yet"
        case .conflicts(let base): "Conflicts with \(base)"
        case .waiting(let who): "Waiting for \(names(who))"
        }
    }

    public var tone: Tone {
        switch self {
        case .ready, .approved: .good
        case .changesRequested, .checksFailed, .conflicts: .bad
        case .draft, .checksRunning, .unasked, .waiting: .calm
        }
    }

    init(_ state: PullState, reviews: [Review]) {
        let verdicts = latestVerdicts(reviews, asked: state.asked).map(\.verdict)
        let isApproved = verdicts.contains(.approved)
        self =
            if state.isDraft { .draft }
            else if verdicts.contains(.changesRequested) { .changesRequested }
            else if state.checks == .failed { .checksFailed }
            else if state.merge == .conflicts { .conflicts(state.base) }
            else if state.merge == .ready, isApproved || state.asked.isEmpty { .ready }
            else if !state.asked.isEmpty { .waiting(state.asked) }
            else if isApproved { .approved }
            else if state.checks == .running { .checksRunning }
            else { .unasked }
    }
}

/// Each person's last word: an approval or a request for changes. Comments do not change it, a dismissal takes it back,
/// and someone who is asked again has not answered yet.
func latestVerdicts(_ reviews: [Review], asked: [String]) -> [Review] {
    var last: [String: Review] = [:]
    for review in reviews.sorted(by: { $0.at < $1.at }) where review.verdict != .commented && !review.author.isBot {
        last[review.author.login.lowercased()] = review
    }
    for login in asked { last[login.lowercased()] = nil }
    return last.values.filter { $0.verdict != .dismissed }.sorted { $0.at < $1.at }
}

/// "dana", "dana and sam", "dana and 2 others".
func names(_ who: [String]) -> String {
    switch who.count {
    case 0: "someone"
    case 1: who[0]
    case 2: "\(who[0]) and \(who[1])"
    default: "\(who[0]) and \(who.count - 1) others"
    }
}

extension Board {
    /// Sorts your own PRs into those with news and the rest.
    mutating func addMine(_ snapshot: Snapshot, memory: Memory, me: String, stacks: [String: [Int: StackPlace]]) {
        // Before the first look at your PRs, nothing on them is news.
        let floor = memory.mineSince ?? .distantFuture
        var quiet: [Row] = []
        for key in snapshot.mine {
            guard let subject = snapshot.subjects[key] else { continue }
            let notes = snapshot.details[key]?.notes ?? [], reviews = snapshot.details[key]?.reviews ?? [], state = snapshot.states[key]
            var row = Row(subject: subject, url: subject.url, isNew: false, at: subject.createdAt, stack: stacks[key.repo]?[key.number], signature: "")
            row.standing = state.map { Standing($0, reviews: reviews) }

            // Your own comment or reply answers everything before it.
            let mine = (notes.filter { $0.author.isSame(as: me) }.map(\.at) + (snapshot.details[key]?.myReviews.map(\.at) ?? [])).max() ?? .distantPast
            let seen = max(mine, memory.acknowledged[key] ?? .distantPast, floor)
            let verdicts = latestVerdicts(reviews, asked: state?.asked ?? []).filter { $0.at > seen }
            let said = Set(verdicts.map(\.id))
            // A review without words counts too: it carries comments on lines, which can be older than the review itself.
            let comments =
                (notes + reviews.filter { $0.verdict == .commented }.map { Note(id: $0.id, author: $0.author, at: $0.at, url: $0.url) })
                .filter { $0.at > seen && !$0.author.isBot && !$0.author.isSame(as: me) && !said.contains($0.id) }.sorted { $0.at < $1.at }
            let problems = (memory.problems[key] ?? [:]).filter { !$0.value.seen }

            var events = verdicts.map { ($0.at, $0.id) } + comments.map { ($0.at, $0.id) }
            events += problems.map { ($0.value.since, $0.key) }
            guard let newest = events.max(by: { ($0.0, $0.1) < ($1.0, $1.1) }) else { quiet.append(row); continue }

            // The one that asks most of you. Opening the PR answers them all.
            let refused = verdicts.filter { $0.verdict == .changesRequested }, approved = verdicts.filter { $0.verdict == .approved }
            if let first = refused.first {
                (row.reason, row.url) = (.changesRequested(names(refused.map(\.author.login))), first.url)
            } else if problems.keys.contains(where: { $0.hasPrefix("checks") }) {
                (row.reason, row.url) = (.checksFailed, subject.url.appending(path: "checks"))
            } else if !problems.isEmpty {
                row.reason = .conflicts(state?.base ?? "main")
            } else if let first = approved.first {
                (row.reason, row.url) = (.approved(names(approved.map(\.author.login))), first.url)
            } else if let mention = comments.first(where: \.mentionsMe) {
                (row.reason, row.url) = (.mention(mention.author.login, inComment: true), mention.url)
            } else if let first = comments.first {
                var who: [String] = []
                for login in comments.map(\.author.login) where !who.contains(login) { who.append(login) }
                (row.reason, row.url) = (.commentFrom(names(who), several: who.count > 1), first.url)
            }
            row.isNew = true
            row.at = newest.0
            row.signature = "\(key) mine \(newest.1)"
            news.append(row)
        }
        news.sort(by: newestFirst)
        mine = grouped(quiet.sorted(by: newestFirst))
    }
}
