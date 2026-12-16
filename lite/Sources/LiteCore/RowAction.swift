/// What you can do with a row.
public enum RowAction: Hashable, Sendable {
    case open, chat, resume, snooze, wake, clear, copyLink
    /// With the number GitHub gives the stack.
    case openStack(Int)
    /// One row into the selection or out of it, or all out.
    case select, unselect, unselectAll
}

extension Row {
    /// The menu of the row, from top to bottom.
    public func actions(on tab: Tab, canResume: Bool) -> [RowAction] {
        var all: [RowAction] = [.open, canResume ? .resume : .chat]
        if tab == .reviews { all.append(snooze == nil ? .snooze : .wake) }
        all += [.clear, .copyLink]
        if let number = stack?.number { all.append(.openStack(number)) }
        return all
    }

    /// False for an action that would change nothing now. The menu dims it.
    public func allows(_ action: RowAction) -> Bool { action != .clear || isClearable }

    /// What the menu calls an action.
    public func word(for action: RowAction, nap: Nap) -> String {
        switch action {
        case .open:
            switch reason {
            case .comment, .commentFrom: "Open the comment"
            case .mention: "Open the mention"
            default: "Open on GitHub"
            }
        case .chat: "Chat"
        case .resume: "Resume Chat"
        case .snooze: "Snooze \(nap.name)"
        case .wake: "Wake now"
        case .clear: "Clear news"
        case .copyLink: "Copy link"
        case .openStack(let number): "Open stack #\(number)"
        case .select: "Select"
        case .unselect: "Unselect"
        case .unselectAll: "Unselect all"
        }
    }
}
