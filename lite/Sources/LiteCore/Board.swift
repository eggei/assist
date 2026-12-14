import Foundation

public enum Reason: Hashable, Sendable {
    case reReview
    case comment
    /// Who mentioned you, and whether in a comment rather than in the description.
    case mention(String, inComment: Bool)
    // On your own PRs, with who did it.
    case approved(String)
    case changesRequested(String)
    case commentFrom(String, several: Bool)
    case checksFailed
    case conflicts(String)

    public var text: String {
        switch self {
        case .reReview: "Re-review request"
        case .comment: "New comment"
        case .mention(let who, let inComment): inComment ? "\(who) mentioned you in a comment" : "\(who) mentioned you"
        case .approved(let who): "\(who) approved"
        case .changesRequested(let who): "\(who) asked for changes"
        case .commentFrom(let who, let several): "\(several ? "New comments" : "New comment") from \(who)"
        case .checksFailed: "Checks failed"
        case .conflicts(let base): "Conflicts with \(base)"
        }
    }

    public var tone: Tone {
        switch self {
        case .approved: .good
        case .changesRequested, .checksFailed, .conflicts: .bad
        case .reReview, .comment, .mention, .commentFrom: .calm
        }
    }
}

public struct Row: Identifiable, Hashable, Sendable {
    public var subject: Subject
    /// Why it needs your attention. Nil in the other sections.
    public var reason: Reason?
    /// Where a click goes.
    public var url: URL
    /// The orange dot: you have not opened this yet.
    public var isNew: Bool
    public var at: Date
    public var stack: StackPlace?
    /// Your last review, in Reviewed.
    public var verdict: Verdict?
    /// Where your own PR stands.
    public var standing: Standing?
    /// Set while it is snoozed, in Reviewed.
    public var snooze: Snooze?
    /// The same until something newer happens on the item.
    public var signature: String

    public var id: Key { subject.key }

    /// Clear has something to do: opening the row would remove its dot or take it off the list.
    public var isClearable: Bool {
        switch reason {
        case .comment, .mention: true
        default: isNew
        }
    }

    /// Where your own PR stands, unless the reason says it already.
    public var status: Standing? {
        switch (reason, standing) {
        case (.changesRequested, .changesRequested), (.checksFailed, .checksFailed), (.conflicts, .conflicts): nil
        default: standing
        }
    }
}

/// PRs of one stack, top first, or a single PR.
public struct Group: Identifiable, Hashable, Sendable {
    public var rows: [Row]
    /// Nil for a row of its own, stacked or not.
    public var stack: StackPlace?

    public var id: Key { rows[0].id }
    /// Every open PR of the stack is here.
    public var isWhole: Bool { stack.map { $0.size == rows.count } ?? false }
    /// The number GitHub gives the stack, if it has one for it.
    public var number: Int? { rows.lazy.compactMap { $0.stack?.number }.first }
}

public struct Board: Sendable {
    public var attention: [Row] = []
    public var review: [Group] = []
    public var reviewed: [Row] = []
    /// Your own open PRs: those with news, and the rest.
    public var news: [Row] = []
    public var mine: [Group] = []

    public init() {}

    /// Everything that waits on you.
    public var waiting: [Row] { attention + review.flatMap(\.rows) }
    /// The number at the notch: what waits on you, and your own PRs with news.
    public var count: Int { waiting.count + news.count }
    public var rows: [Row] { waiting + reviewed + news + mine.flatMap(\.rows) }
    public func row(_ key: Key) -> Row? { rows.first { $0.id == key } }

    /// Sorts everything into its sections. Each item shows up once.
    public init(_ snapshot: Snapshot, memory: Memory, me: String) {
        var stacks: [String: [Int: StackPlace]] = [:]
        for (repo, pulls) in snapshot.pulls { stacks[repo] = stackPlaces(pulls) }
        let floor = memory.floor(now: .distantPast)
        var review: [Row] = [], snoozed: [Row] = []

        for key in snapshot.keys where !snapshot.mine.contains(key) {
            guard let subject = snapshot.subjects[key] else { continue }
            let details = snapshot.details[key]
            let requested = snapshot.isRequested(key)
            let reviewed = snapshot.reviewed.contains(key)
            let notes = details?.notes ?? []
            let last = details?.myReviews.max { $0.at < $1.at }

            // Your own reply or review answers everything before it.
            let mine = notes.filter { $0.author.isSame(as: me) }.map(\.at).max() ?? .distantPast
            let seen = max(mine, last?.at ?? .distantPast, memory.acknowledged[key] ?? .distantPast, floor)
            let unseen = notes.filter { $0.at > seen && !$0.author.isBot && !$0.author.isSame(as: me) }.sorted { $0.at < $1.at }
            let described = subject.mentionsMe && subject.createdAt > seen && !subject.author.isBot && !subject.author.isSame(as: me)
            let mention = unseen.first(where: \.mentionsMe)

            var row = Row(
                subject: subject, url: subject.url, isNew: false, at: subject.updatedAt,
                stack: stacks[key.repo]?[key.number], signature: "")
            /// Nil is Waiting for your review, which is grouped later.
            func put(_ section: WritableKeyPath<Board, [Row]>?) {
                if let snooze = memory.snoozed[key] {
                    // It opens the PR itself, whatever happened on it.
                    snoozed.append(Row(subject: subject, url: subject.url, isNew: false, at: snooze.since, stack: row.stack, snooze: snooze, signature: "\(key) snoozed"))
                    return
                }
                if section != \.reviewed, let time = memory.woken[key] {
                    row.isNew = true
                    row.signature += " woken \(time.timeIntervalSince1970)"
                }
                if let section { self[keyPath: section].append(row) } else { review.append(row) }
            }
            func attention(_ reason: Reason, url: URL, at: Date, latest: Date, id: String) {
                row.reason = reason
                row.url = url
                row.at = latest
                row.isNew = latest > memory.startedAt ?? .distantPast
                row.signature = "\(key) \(id)"
                put(\.attention)
            }

            if described {
                attention(.mention(subject.author.login, inComment: false), url: subject.url, at: subject.createdAt, latest: subject.createdAt, id: "description")
            } else if let mention, let newest = unseen.last(where: \.mentionsMe) {
                attention(.mention(mention.author.login, inComment: true), url: mention.url, at: mention.at, latest: newest.at, id: newest.id)
            } else if requested {
                let request = memory.requests[key]
                row.at = request?.since ?? subject.updatedAt
                row.isNew = !(request?.opened ?? true)
                row.signature = "\(key) request \(request?.after?.timeIntervalSince1970 ?? 0)"
                if reviewed {
                    row.reason = .reReview
                    put(\.attention)
                } else {
                    put(nil)
                }
            } else if reviewed, let oldest = unseen.first, let newest = unseen.last {
                attention(.comment, url: oldest.url, at: oldest.at, latest: newest.at, id: newest.id)
            } else if reviewed {
                row.verdict = last?.verdict ?? .commented
                row.at = last?.at ?? subject.updatedAt
                put(\.reviewed)
            }
        }

        attention.sort(by: newestFirst)
        reviewed = snoozed.sorted(by: newestFirst) + reviewed.sorted(by: newestFirst)
        self.review = grouped(review.sorted(by: newestFirst))
        addMine(snapshot, memory: memory, me: me, stacks: stacks)
    }
}

func newestFirst(_ a: Row, _ b: Row) -> Bool { a.at == b.at ? a.id.description < b.id.description : a.at > b.at }

/// Puts the PRs of one stack together, stacks before single PRs, and new single PRs first.
func grouped(_ rows: [Row]) -> [Group] {
    var groups: [Group] = []
    var singles: [Row] = []
    var done: Set<String> = []
    for row in rows {
        guard let stack = row.stack else { singles.append(row); continue }
        let id = "\(row.id.repo) \(stack.id)"
        guard done.insert(id).inserted else { continue }
        let members = rows.filter { $0.id.repo == row.id.repo && $0.stack?.id == stack.id }
            .sorted { ($0.stack!.position, $0.id.number) > ($1.stack!.position, $1.id.number) }
        if members.count > 1 { groups.append(Group(rows: members, stack: stack)) } else { singles.append(row) }
    }
    return groups + (singles.filter(\.isNew) + singles.filter { !$0.isNew }).map { Group(rows: [$0], stack: nil) }
}
