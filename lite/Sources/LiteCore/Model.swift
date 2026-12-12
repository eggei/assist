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

    public init(readFor: Date, notes: [Note] = [], myReviews: [MyReview] = []) {
        self.readFor = readFor
        self.notes = notes
        self.myReviews = myReviews
    }
}

/// An open PR of a repo with its branches, to find stacks.
public struct PullRef: Hashable, Codable, Sendable {
    public var number: Int
    public var base: String
    /// Nil for a PR from a fork: nothing in this repo can build on its branch.
    public var head: String?

    public init(_ number: Int, base: String, head: String?) {
        self.number = number
        self.base = base
        self.head = head
    }
}

/// Everything known about GitHub after a refresh.
public struct Snapshot: Codable, Sendable {
    public var requested: Set<Key>
    public var reviewed: Set<Key>
    public var mentioned: Set<Key>
    public var subjects: [Key: Subject]
    public var details: [Key: Details]
    public var pulls: [String: [PullRef]]

    public init(
        requested: Set<Key> = [], reviewed: Set<Key> = [], mentioned: Set<Key> = [],
        subjects: [Key: Subject] = [:], details: [Key: Details] = [:], pulls: [String: [PullRef]] = [:]
    ) {
        self.requested = requested
        self.reviewed = reviewed
        self.mentioned = mentioned
        self.subjects = subjects
        self.details = details
        self.pulls = pulls
    }

    /// Whether a review of yours is asked for. For a moment after you review, one search can still
    /// list the request while another already knows better: nothing happened on the PR since then.
    public func isRequested(_ key: Key) -> Bool {
        guard requested.contains(key) else { return false }
        guard let last = details[key]?.myReviews.map(\.at).max(), let subject = subjects[key] else { return true }
        return subject.updatedAt > last.addingTimeInterval(5)
    }

    public var keys: Set<Key> { requested.union(reviewed).union(mentioned) }

    /// Items whose comments and reviews must be read (again). A first review request needs none,
    /// and neither does a mention on something that has been quiet since `floor`.
    public func needDetails(since floor: Date) -> [Key] {
        reviewed.union(mentioned)
            .filter { key in
                guard let subject = subjects[key], details[key]?.readFor != subject.updatedAt else { return false }
                return reviewed.contains(key) || subject.updatedAt > floor
            }
            .sorted { $0.description < $1.description }
    }

    /// Drops what no search lists any more, such as merged PRs.
    public mutating func forgetRest() {
        let keys = keys
        subjects = subjects.filter { keys.contains($0.key) }
        details = details.filter { keys.contains($0.key) }
        let repos = Set(keys.map(\.repo))
        pulls = pulls.filter { repos.contains($0.key) }
    }
}
