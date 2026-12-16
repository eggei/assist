import Foundation

/// The PRs you selected with ⇧ or ⌘, all in one repository, to act on them together.
/// The selected row of the list is something else: the cursor, which the arrow keys and the mouse move.
public struct Selection: Equatable, Sendable {
    /// In the order they were selected.
    public private(set) var keys: [Key] = []
    /// Where the range of ⇧↑ ⇧↓ starts, what was selected before it, and where it ends now.
    private var anchor: Key?
    private var before: [Key] = []
    private var end: Key?

    public init() {}

    public var isEmpty: Bool { keys.isEmpty }
    public var count: Int { keys.count }
    public var repository: String? { keys.first?.repo }
    public func contains(_ key: Key) -> Bool { keys.contains(key) }
    /// Only rows of the repository that is selected in already.
    public func allows(_ key: Key) -> Bool { repository.map { $0 == key.repo } ?? true }
    /// What to do first, when a row of another repository is refused.
    public var refusal: String? { repository.map { "Unselect \($0) first" } }

    /// ⌘→ or ⌘-click. False for a row of another repository.
    public mutating func add(_ key: Key) -> Bool {
        guard allows(key) else { return false }
        if !keys.contains(key) { keys.append(key) }
        anchor = nil
        return true
    }

    /// ⌘←.
    public mutating func remove(_ key: Key) {
        keys.removeAll { $0 == key }
        anchor = nil
    }

    /// ⌘-click. False when it was refused.
    public mutating func toggle(_ key: Key) -> Bool {
        if keys.contains(key) {
            remove(key)
            return true
        }
        return add(key)
    }

    public mutating func clear() { self = Selection() }

    /// ⇧↓ with `step` 1, ⇧↑ with -1. The range goes from where the first ⇧ was pressed to the row the cursor goes to, and stops at the edge of `block`.
    /// Returns that row, the same one at the edge. Nil for a row of another repository.
    public mutating func extend(from cursor: Key, by step: Int, in block: [Key]) -> Key? {
        guard let at = block.firstIndex(of: cursor) else { return nil }
        let to = block[min(max(at + step, 0), block.count - 1)]
        return extend(from: cursor, to: to, in: block) ? to : nil
    }

    /// ⇧-click on `key`: the range from where it started, or from the cursor, to that row.
    public mutating func extend(from cursor: Key?, to key: Key, in block: [Key]) -> Bool {
        guard allows(key), block.contains(key) else { return false }
        // The cursor went elsewhere since the last range: a new one starts there.
        if anchor == nil || end != cursor || !block.contains(anchor!) {
            anchor = cursor.flatMap { block.contains($0) ? $0 : nil } ?? key
            before = keys
        }
        let a = block.firstIndex(of: anchor!)!, b = block.firstIndex(of: key)!
        let span = block[min(a, b)...max(a, b)]
        keys = before + span.filter { !before.contains($0) }
        end = key
        return true
    }

    /// Only what the list still shows stays selected: after a refresh, a fold, or Reviewed closing.
    public mutating func keep(_ shown: Set<Key>) {
        guard keys.contains(where: { !shown.contains($0) }) else { return }
        keys.removeAll { !shown.contains($0) }
        before.removeAll { !shown.contains($0) }
        if anchor.map(shown.contains) != true { anchor = nil }
    }

    /// The rows an action is about: all selected ones when `cursor` is one of several, otherwise the cursor alone.
    /// With `always`, ⌘C and ⌘↵, the selection wherever the cursor is.
    public func rows(for cursor: Key, always: Bool = false) -> [Key] {
        if always, !keys.isEmpty { return keys }
        return keys.count > 1 && keys.contains(cursor) ? keys : [cursor]
    }

    public enum Escape: Sendable { case unselect, back, close }

    /// What esc does. A menu that is open takes it first, without the list. A pinned list does not close.
    public func escape(inSettings: Bool) -> Escape { inSettings ? .back : isEmpty ? .close : .unselect }
}

/// Where ⇧↑ ⇧↓ can go: the rows of each open repository, and in Reviewed the rows next to each other in one repository.
public func selectionBlocks(_ repositories: [Repository], folded: Set<String>, reviewed: [Row]) -> [[Key]] {
    let open = repositories.filter { !folded.contains($0.id) }.map { $0.rows.map(\.id) }.filter { !$0.isEmpty }
    var runs: [[Key]] = []
    for row in reviewed {
        if let last = runs.indices.last, runs[last][0].repo == row.id.repo { runs[last].append(row.id) } else { runs.append([row.id]) }
    }
    return open + runs
}

extension Selection {
    /// The menu of `row`: for all selected rows when it is one of several, otherwise for it alone, with Select or Unselect at the end.
    /// `rows` holds the selected rows and `row`.
    public func actions(for row: Row, among rows: [Row], on tab: Tab, canResume: Bool) -> [RowAction] {
        let all = self.rows(for: row.id)
        guard all.count > 1 else { return row.actions(on: tab, canResume: canResume) + [contains(row.id) ? .unselect : .select] }
        let selected = rows.filter { all.contains($0.id) }
        // A chat about several PRs is always a new one.
        var actions: [RowAction] = [.open, .chat]
        if tab == .reviews { actions.append(selected.allSatisfy { $0.snooze != nil } ? .wake : .snooze) }
        actions += [.clear, .copyLink]
        let stacks = Set(selected.map { $0.stack?.number })
        if stacks.count == 1, let number = stacks.first ?? nil { actions.append(.openStack(number)) }
        return actions + [.unselect, .unselectAll]
    }

    /// False for an action that would change nothing now. The menu dims it.
    public func allows(_ action: RowAction, for row: Row, among rows: [Row]) -> Bool {
        let all = self.rows(for: row.id)
        switch action {
        case .select: return allows(row.id)
        case .clear where all.count > 1: return rows.contains { all.contains($0.id) && $0.isClearable }
        default: return row.allows(action)
        }
    }

    /// What the menu calls an action, with how many rows it is about.
    public func word(for action: RowAction, among rows: [Row], nap: Nap) -> String {
        let n = rows.count
        switch action {
        case .open: return "Open \(n) PRs"
        case .chat, .resume: return "Chat about \(n) PRs"
        case .snooze: return "Snooze \(n) PRs, \(nap.name)"
        case .wake: return "Wake \(n) PRs"
        case .clear:
            let news = rows.count(where: \.isClearable)
            return news == 0 ? "Clear news" : "Clear news on \(news) \(news == 1 ? "PR" : "PRs")"
        case .copyLink: return "Copy \(n) links"
        case .openStack(let number): return "Open stack #\(number)"
        case .select: return "Select"
        case .unselect: return "Unselect"
        case .unselectAll: return "Unselect all"
        }
    }
}

/// The links of several PRs, one per line. Claude only takes them in, as for one PR.
public func chatPrompt(_ urls: [URL]) -> String {
    "Context only. Reply \"OK\" and wait for my instructions.\n\n" + urls.map(\.absoluteString).joined(separator: "\n")
}

/// The title of the terminal of a chat about several PRs.
public func chatTitle(count: Int, repo: String) -> String { "\(count) PRs in \(repo)" }
