import LiteCore
import SwiftUI

extension AppModel.RowAction {
    func word(nap: Nap) -> String {
        switch self {
        case .chat: "Chat"
        case .resume: "Resume Chat"
        case .snooze: "Snooze \(nap.short)"
        case .wake: "Wake now"
        case .clear: "Clear"
        }
    }

    var key: String {
        switch self {
        case .chat, .resume: "⌘ ↵"
        case .snooze, .wake: "⌘ ⌫"
        case .clear: "⌫"
        }
    }

    var mark: Mark.Kind {
        switch self {
        case .chat, .resume: .comment
        case .snooze: .moon
        case .wake: .sun
        case .clear: .quiet
        }
    }

    /// With the key below the word, or beside it on a row of one line.
    func width(isSlim: Bool) -> Double {
        switch self {
        case .chat: isSlim ? 102 : 84
        case .resume, .snooze: isSlim ? 148 : 112
        case .wake: isSlim ? 140 : 100
        case .clear: 84
        }
    }
}

/// A row that moves aside under two fingers or the mouse, and shows what else you can do with it.
struct SwipeRow<Content: View>: View {
    var model: AppModel
    var row: Row
    @ViewBuilder var content: Content
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityReduceMotion) private var isStill
    @State private var dragged: CGFloat?
    private var isSelected: Bool { model.selected == .row(row.id) }

    var body: some View {
        let pull = model.pull.flatMap { $0.key == row.id ? $0 : nil }, x = pull?.x ?? 0
        Button { model.click(row) } label: {
            content.contentShape(.rect)
                .background(isSelected ? theme.selected : .clear, in: .rect(cornerRadius: 8))
        }
        .buttonStyle(.plain).help(row.subject.key.description)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityActions {
            ForEach([Swipe.Side.right, .left], id: \.self) { side in
                if let action = model.action(side, on: row) { Button(action.word(nap: model.nap)) { model.run(action, on: row) } }
            }
            if model.tab == .reviews, row.isClearable { Button("Clear") { model.run(.clear, on: row) } }
            if let number = row.stack?.number { Button("Open stack") { model.openStack(number, of: row.id) } }
        }
        .offset(x: x)
        .background(alignment: .leading) { button(.left, width: x - Swipe.gap, acts: pull?.swipe.acts(at: x) == true) }
        .background(alignment: .trailing) { button(.right, width: -x - Swipe.gap, acts: pull?.swipe.acts(at: x) == true) }
        .clipShape(.rect(cornerRadius: 8))
        .animation(pull?.isHeld == true || isStill ? nil : .easeOut(duration: 0.22), value: x)
        .contentShape(.rect)
        .highPriorityGesture(drag)
        .modifier(Selects(model: model, stop: .row(row.id)))
        .background { RowPlace(key: row.id) }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { model.widths[row.id] = $0 }
    }

    private var drag: some Gesture {
        DragGesture(minimumDistance: 6)
            .onChanged { drag in
                let x = drag.translation.width
                // Up and down is not a swipe.
                if dragged == nil, abs(x) <= abs(drag.translation.height) { return }
                model.pull(row, by: x - (dragged ?? 0))
                dragged = x
            }
            .onEnded { _ in
                if dragged != nil { model.letGo() }
                dragged = nil
            }
    }

    /// Always there, so it can shrink away with the row. At rest it has no width.
    @ViewBuilder private func button(_ side: Swipe.Side, width: Double, acts: Bool) -> some View {
        if let action = model.action(side, on: row) {
            let isSlim = model.isSlim(row), width = max(0, width)
            // Past the middle the word is next to the row: letting go now runs it.
            let edge: Alignment = (side == .left) == acts ? .trailing : .leading
            Button { model.run(action, on: row) } label: {
                label(action, isSlim: isSlim).frame(width: action.width(isSlim: isSlim)).frame(maxHeight: .infinity)
                    .frame(width: width, alignment: edge)
                    .background(acts ? theme.acting : theme.action).clipShape(.rect(cornerRadius: 8)).contentShape(.rect)
            }
            .buttonStyle(.plain).opacity(width > 0 ? 1 : 0).accessibilityHidden(true)
        }
    }

    private func label(_ action: AppModel.RowAction, isSlim: Bool) -> some View {
        let layout = isSlim ? AnyLayout(HStackLayout(spacing: 7)) : AnyLayout(VStackLayout(spacing: 4))
        return layout {
            HStack(spacing: 5) {
                Icon(kind: action.mark, size: 14, weight: 2.2)
                Text(action.word(nap: model.nap)).font(.system(size: 12, weight: .semibold)).lineLimit(1).fixedSize()
            }
            Keys(action.key)
        }
        .foregroundStyle(theme.ink)
    }
}

/// Selecting with the pointer, but not when the list scrolls under a pointer at rest, nor while a row is held aside.
struct Selects: ViewModifier {
    var model: AppModel
    var stop: Stop
    @MainActor private static var last = NSPoint.zero

    func body(content: Content) -> some View {
        content.onContinuousHover { phase in
            guard case .active = phase else { return }
            let now = NSEvent.mouseLocation
            if now != Selects.last, model.selected != stop, model.pull?.isHeld != true { model.selected = stop }
            Selects.last = now
        }
    }
}
