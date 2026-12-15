import Foundation

/// What you have already seen. Only this Mac knows it, so it is saved.
public struct Memory: Codable, Sendable {
    public struct Request: Codable, Hashable, Sendable {
        /// Your latest review when the request was first seen. A newer one means a new request.
        public var after: Date?
        public var since: Date
        public var opened: Bool
    }

    /// Failed checks or conflicts on a PR of yours.
    public struct Problem: Codable, Hashable, Sendable {
        public var since: Date
        public var seen: Bool
    }

    /// When assist lite first looked. What was waiting by then gets no dot.
    public var startedAt: Date?
    /// Comments and mentions up to this time are acknowledged.
    public var acknowledged: [Key: Date] = [:]
    public var requests: [Key: Request] = [:]
    /// New things the notch has glowed for.
    public var announced: Set<String> = []
    /// When assist lite first looked at your own PRs. What happened on them before is no news.
    public var mineSince: Date?
    /// What is wrong with your own PRs now, by `PullState.problems`.
    public var problems: [Key: [String: Problem]] = [:]
    public var snoozed: [Key: Snooze] = [:]
    /// PRs that came back from a snooze, and when. They have a dot until you open them.
    public var woken: [Key: Date] = [:]
    public var chats: [Key: Chat] = [:]
    /// Where you said a repository is, by "owner/repo".
    public var folders: [String: String] = [:]
    /// The tab the list was last on. It opens there again.
    public var tab = Tab.reviews
    /// The repositories you folded, on each tab.
    public var folded: [Tab: Set<String>] = [:]
    /// The top left corner of the list, if you pinned it. It opens there with the app.
    public var pinnedAt: CGPoint?

    public init() {}

    public init(from decoder: any Decoder) throws {
        let saved = try decoder.container(keyedBy: CodingKeys.self)
        startedAt = try saved.decodeIfPresent(Date.self, forKey: .startedAt)
        acknowledged = try saved.decode([Key: Date].self, forKey: .acknowledged)
        requests = try saved.decode([Key: Request].self, forKey: .requests)
        announced = try saved.decode(Set<String>.self, forKey: .announced)
        // Missing in a list saved before your own PRs were on it.
        mineSince = try saved.decodeIfPresent(Date.self, forKey: .mineSince)
        problems = try saved.decodeIfPresent([Key: [String: Problem]].self, forKey: .problems) ?? [:]
        // Missing in a list saved before chats and snoozes.
        snoozed = try saved.decodeIfPresent([Key: Snooze].self, forKey: .snoozed) ?? [:]
        woken = try saved.decodeIfPresent([Key: Date].self, forKey: .woken) ?? [:]
        chats = try saved.decodeIfPresent([Key: Chat].self, forKey: .chats) ?? [:]
        folders = try saved.decodeIfPresent([String: String].self, forKey: .folders) ?? [:]
        // Missing in a list saved before it was sorted by repository.
        tab = try saved.decodeIfPresent(Tab.self, forKey: .tab) ?? .reviews
        folded = try saved.decodeIfPresent([Tab: Set<String>].self, forKey: .folded) ?? [:]
        // Missing in a list saved before you could pin it.
        pinnedAt = try saved.decodeIfPresent(CGPoint.self, forKey: .pinnedAt)
    }

    /// Comments older than this at the first launch are left alone: an old thread is not news.
    static let lookBack: TimeInterval = 7 * 24 * 3600

    /// Takes in a refresh: remembers new review requests and forgets finished ones.
    public mutating func take(_ snapshot: Snapshot, now: Date) {
        let first = startedAt == nil
        if first { startedAt = now }
        requests = requests.filter { snapshot.isRequested($0.key) }
        for key in snapshot.requested where snapshot.isRequested(key) {
            let after = snapshot.details[key]?.myReviews.map(\.at).max()
            if let known = requests[key], known.after == after { continue }
            let since = first ? snapshot.subjects[key]?.updatedAt ?? now : now
            requests[key] = Request(after: after, since: since, opened: first)
        }
        let firstMine = mineSince == nil
        if firstMine { mineSince = now }
        let known = problems
        problems = [:]
        for key in snapshot.mine {
            for id in snapshot.states[key]?.problems ?? [] {
                problems[key, default: [:]][id] = known[key]?[id] ?? Problem(since: now, seen: firstMine)
            }
        }
        let keys = snapshot.keys
        acknowledged = acknowledged.filter { keys.contains($0.key) }
        // A PR that was merged, closed or no longer needs you takes its snooze with it.
        snoozed = snoozed.filter { keys.contains($0.key) }
        woken = woken.filter { keys.contains($0.key) }
        chats = chats.filter { keys.contains($0.key) || now.timeIntervalSince($0.value.startedAt) < Chat.keep }
        wake(now: now)
    }

    /// You opened the item, or read it on GitHub at `time`.
    public mutating func acknowledge(_ key: Key, upTo time: Date) {
        acknowledged[key] = max(acknowledged[key] ?? .distantPast, time)
    }

    /// You opened a row, or cleared it. That answers every comment so far, and a review request loses its dot.
    /// Opening a snoozed row changes nothing: it still comes back.
    public mutating func open(_ row: Row, in snapshot: Snapshot) {
        guard row.snooze == nil else { return }
        woken[row.id] = nil
        if snapshot.mine.contains(row.id) {
            let details = snapshot.details[row.id]
            acknowledge(row.id, upTo: ((details?.notes.map(\.at) ?? []) + (details?.reviews.map(\.at) ?? [])).max() ?? .distantPast)
            for id in (problems[row.id] ?? [:]).keys { problems[row.id]?[id]?.seen = true }
            return
        }
        requests[row.id]?.opened = true
        switch row.reason {
        case .comment, .mention: acknowledge(row.id, upTo: snapshot.details[row.id]?.notes.map(\.at).max() ?? row.at)
        default: break
        }
    }

    /// Nothing older than this is ever listed as a comment or mention.
    public func floor(now: Date) -> Date { (startedAt ?? now).addingTimeInterval(-Memory.lookBack) }

    /// What is new on the board and the notch has not glowed for yet.
    public mutating func announce(_ board: Board) -> [Row] {
        let new = board.waiting.filter(\.isNew) + board.news
        let fresh = new.filter { !announced.contains($0.signature) }
        announced = Set(new.map(\.signature))
        return fresh
    }
}
