import Foundation

/// What Snooze or Clear changed on some PRs, to put it back for a moment.
/// It is about those PRs alone, and only about what is still as the action left it: news that came meanwhile stays news.
public struct Undo: Sendable {
    /// Long enough to read the line and reach ⌘Z.
    public static let lasts: TimeInterval = 8

    /// What Memory knows about one PR.
    private struct Seen: Sendable {
        var request: Memory.Request?
        var acknowledged: Date?
        var problems: [String: Memory.Problem]
        var snooze: Snooze?
        var woken: Date?

        init(_ key: Key, in memory: Memory) {
            (request, acknowledged, problems) = (memory.requests[key], memory.acknowledged[key], memory.problems[key] ?? [:])
            (snooze, woken) = (memory.snoozed[key], memory.woken[key])
        }
    }

    /// What happened, for the footer.
    public var text: String
    private var changes: [Key: (before: Seen, after: Seen)]

    /// `memory` before the action and after it, and the PRs the action was about.
    public init(_ text: String, of keys: [Key], from before: Memory, to after: Memory) {
        self.text = text
        changes = Dictionary(keys.map { ($0, (Seen($0, in: before), Seen($0, in: after))) }) { first, _ in first }
    }

    public func putBack(in memory: inout Memory) {
        for (key, (before, after)) in changes {
            let now = Seen(key, in: memory)
            if now.request == after.request { memory.requests[key] = before.request }
            if now.acknowledged == after.acknowledged { memory.acknowledged[key] = before.acknowledged }
            if now.snooze == after.snooze { memory.snoozed[key] = before.snooze }
            if now.woken == after.woken { memory.woken[key] = before.woken }
            for (id, problem) in after.problems where now.problems[id] == problem { memory.problems[key]?[id] = before.problems[id] }
        }
    }
}

extension Nap {
    /// The footer after a snooze of so many PRs.
    public func done(_ count: Int) -> String { count == 1 ? "Snoozed for \(name)" : "\(count) PRs snoozed for \(short)" }
}

/// The footer after the news of a row was cleared, or of several selected ones.
public func clearedText(_ count: Int, ofSelection: Bool) -> String {
    ofSelection ? "News on \(count) \(count == 1 ? "PR" : "PRs") cleared" : "News cleared"
}
