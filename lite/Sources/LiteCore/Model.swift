import Foundation

/// One pull request or issue: "acme/web#12".
public struct Key: Hashable, Codable, Sendable, CustomStringConvertible {
    public var repo: String
    public var number: Int

    public init(_ repo: String, _ number: Int) {
        self.repo = repo
        self.number = number
    }

    public var description: String { "\(repo)#\(number)" }
}

public struct Person: Hashable, Codable, Sendable {
    public var login: String
    public var avatar: URL?
    public var isBot: Bool

    public init(_ login: String, avatar: URL? = nil, isBot: Bool = false) {
        self.login = login
        self.avatar = avatar
        self.isBot = isBot || login.hasSuffix("[bot]")
    }

    /// Logins ignore case on GitHub.
    public func isSame(as other: String) -> Bool { login.lowercased() == other.lowercased() }
}

/// A PR or issue as the search lists it.
public struct Subject: Hashable, Codable, Sendable {
    public var key: Key
    public var title: String
    public var author: Person
    public var url: URL
    public var isPull: Bool
    public var createdAt: Date
    public var updatedAt: Date
    /// The description mentions you.
    public var mentionsMe: Bool

    public init(key: Key, title: String, author: Person, url: URL, isPull: Bool = true, createdAt: Date, updatedAt: Date, mentionsMe: Bool = false) {
        self.key = key
        self.title = title
        self.author = author
        self.url = url
        self.isPull = isPull
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.mentionsMe = mentionsMe
    }
}

/// A comment, a comment on a line, or a review with text.
public struct Note: Hashable, Codable, Sendable {
    public var id: String
    public var author: Person
    public var at: Date
    public var url: URL
    public var mentionsMe: Bool

    public init(id: String, author: Person, at: Date, url: URL, mentionsMe: Bool = false) {
        self.id = id
        self.author = author
        self.at = at
        self.url = url
        self.mentionsMe = mentionsMe
    }
}

public enum Verdict: String, Codable, Sendable {
    case approved, changesRequested, commented, dismissed
}

public struct MyReview: Hashable, Codable, Sendable {
    public var verdict: Verdict
    public var at: Date

    public init(_ verdict: Verdict, at: Date) {
        self.verdict = verdict
        self.at = at
    }
}

/// What a PR's or issue's own pages say.
public struct Details: Codable, Sendable {
    /// The subject's `updatedAt` these were read for. When it moves, they are read again.
    public var readFor: Date
    public var notes: [Note]
    public var myReviews: [MyReview]
    /// Other people's reviews. Only your own PRs need them.
    public var reviews: [Review]

    public init(readFor: Date, notes: [Note] = [], myReviews: [MyReview] = [], reviews: [Review] = []) {
        self.readFor = readFor
        self.notes = notes
        self.myReviews = myReviews
        self.reviews = reviews
    }

    public init(from decoder: any Decoder) throws {
        let saved = try decoder.container(keyedBy: CodingKeys.self)
        readFor = try saved.decode(Date.self, forKey: .readFor)
        notes = try saved.decode([Note].self, forKey: .notes)
        myReviews = try saved.decode([MyReview].self, forKey: .myReviews)
        // Missing in an older saved list.
        reviews = try saved.decodeIfPresent([Review].self, forKey: .reviews) ?? []
    }
}

/// An open PR of a repo with its branches, to find stacks.
public struct PullRef: Hashable, Codable, Sendable {
    public var number: Int
    public var base: String
    /// Nil for a PR from a fork: nothing in this repo can build on its branch.
    public var head: String?
    /// The number GitHub gives the stack it is in. Nil for PRs that only build on each other's branches.
    public var stack: Int?

    public init(_ number: Int, base: String, head: String?, stack: Int? = nil) {
        self.number = number
        self.base = base
        self.head = head
        self.stack = stack
    }
}

/// Everything known about GitHub after a refresh.
public struct Snapshot: Codable, Sendable {
    public var requested: Set<Key>
    public var reviewed: Set<Key>
    public var mentioned: Set<Key>
    /// Your own open PRs.
    public var mine: Set<Key>
    public var subjects: [Key: Subject]
    public var details: [Key: Details]
    public var states: [Key: PullState]
    public var pulls: [String: [PullRef]]

    public init(
        requested: Set<Key> = [], reviewed: Set<Key> = [], mentioned: Set<Key> = [], mine: Set<Key> = [],
        subjects: [Key: Subject] = [:], details: [Key: Details] = [:], states: [Key: PullState] = [:], pulls: [String: [PullRef]] = [:]
    ) {
        self.requested = requested
        self.reviewed = reviewed
        self.mentioned = mentioned
        self.mine = mine
        self.subjects = subjects
        self.details = details
        self.states = states
        self.pulls = pulls
    }

    public init(from decoder: any Decoder) throws {
        let saved = try decoder.container(keyedBy: CodingKeys.self)
        requested = try saved.decode(Set<Key>.self, forKey: .requested)
        reviewed = try saved.decode(Set<Key>.self, forKey: .reviewed)
        mentioned = try saved.decode(Set<Key>.self, forKey: .mentioned)
        subjects = try saved.decode([Key: Subject].self, forKey: .subjects)
        details = try saved.decode([Key: Details].self, forKey: .details)
        pulls = try saved.decode([String: [PullRef]].self, forKey: .pulls)
        // Missing in a list saved before your own PRs were on it.
        mine = try saved.decodeIfPresent(Set<Key>.self, forKey: .mine) ?? []
        states = try saved.decodeIfPresent([Key: PullState].self, forKey: .states) ?? [:]
    }

    /// Whether a review of yours is asked for. For a moment after you review, one search can still
    /// list the request while another already knows better: nothing happened on the PR since then.
    public func isRequested(_ key: Key) -> Bool {
        guard requested.contains(key) else { return false }
        guard let last = details[key]?.myReviews.map(\.at).max(), let subject = subjects[key] else { return true }
        return subject.updatedAt > last.addingTimeInterval(5)
    }

    /// Whether you submitted a review. The `reviewed-by:` search also lists a PR where you only started one,
    /// and until its reviews are read nothing says which it is: it does not count yet.
    public func hasReviewed(_ key: Key) -> Bool {
        reviewed.contains(key) && details[key]?.myReviews.isEmpty == false
    }

    public var keys: Set<Key> { requested.union(reviewed).union(mentioned).union(mine) }

    /// Items whose comments and reviews must be read (again). A first review request needs none,
    /// and neither does a mention on something that has been quiet since `floor`.
    public func needDetails(since floor: Date) -> [Key] {
        reviewed.union(mentioned).union(mine)
            .filter { key in
                guard let subject = subjects[key], details[key]?.readFor != subject.updatedAt || mine.contains(key) && states[key] == nil else { return false }
                return reviewed.contains(key) || mine.contains(key) || subject.updatedAt > floor
            }
            .sorted { $0.description < $1.description }
    }

    /// Drops what no search lists any more, such as merged PRs.
    public mutating func forgetRest() {
        let keys = keys
        subjects = subjects.filter { keys.contains($0.key) }
        details = details.filter { keys.contains($0.key) }
        states = states.filter { mine.contains($0.key) }
        let repos = Set(keys.map(\.repo))
        pulls = pulls.filter { repos.contains($0.key) }
    }
}
