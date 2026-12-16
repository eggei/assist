import LiteCore
import SwiftUI

/// A row that opens with a click, and shows what else you can do with it with a right-click. ⌘-click selects it, ⇧-click the rows up to it.
struct ActionRow<Content: View>: View {
    var model: AppModel
    var row: Row
    @ViewBuilder var content: Content
    @Environment(\.theme) private var theme
    /// The cursor, gray.
    private var isSelected: Bool { model.selected == .row(row.id) }
    /// Selected to act on with others: a check, and a light from it.
    private var isPicked: Bool { model.selection.contains(row.id) }

    var body: some View {
        Button { model.click(row) } label: {
            content.contentShape(.rect)
                .background {
                    // The gray goes under the light, so the pointer never hides what is selected.
                    ZStack {
                        theme.selected.isCursor(isSelected)
                        SelectionGlow().paced(isPicked ? Motion.light : Motion.leave) { $0.opacity(isPicked ? 1 : 0) }
                    }
                    .clipShape(.rect(cornerRadius: 8))
                }
                .overlay { CursorRing(isOn: isSelected && model.isByKey) }
                .overlay(alignment: .topLeading) { if isPicked { SelectedMark().transition(Soft.mark) } }
        }
        .buttonStyle(.plain).help(row.subject.key.description)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityValue(isPicked ? "Selected" : "")
        .accessibilityActions {
            // Opening is what the row itself does.
            ForEach(model.actions(on: row).filter { $0 != .open && row.allows($0) }, id: \.self) { action in
                Button(row.word(for: action, nap: model.nap)) { model.run(action, on: row) }
            }
        }
        .overlay { MenuArea(model: model, row: row) }
        .modifier(Selects(model: model, stop: .row(row.id)))
    }
}

/// The gray of the cursor is faint, so the arrow keys give it a ring. The pointer does not need one.
struct CursorRing: View {
    var isOn: Bool
    @Environment(\.theme) private var theme

    var body: some View { RoundedRectangle(cornerRadius: 8).strokeBorder(theme.focus, lineWidth: 1.5).isCursor(isOn).allowsHitTesting(false) }
}

/// Selecting with the pointer, but not when the list scrolls under a pointer at rest.
struct Selects: ViewModifier {
    var model: AppModel
    var stop: Stop
    @MainActor private static var last = NSPoint.zero

    func body(content: Content) -> some View {
        content.onContinuousHover { phase in
            guard case .active = phase else { return }
            let now = NSEvent.mouseLocation
            if now != Selects.last { model.point(at: stop) }
            Selects.last = now
        }
    }
}

/// The check of a selected row, on its top left corner.
struct SelectedMark: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Circle().fill(theme.pick).frame(width: 10, height: 10)
            .overlay {
                Path { $0.move(to: CGPoint(x: 1, y: 3.1)); $0.addLine(to: CGPoint(x: 2.35, y: 4.45)); $0.addLine(to: CGPoint(x: 5, y: 1.7)) }
                    .stroke(theme.onPick, style: StrokeStyle(lineWidth: 1.35, lineCap: .round, lineJoin: .round)).frame(width: 6, height: 6)
            }
            .accessibilityHidden(true)
    }
}

/// Teal light that spreads from the check and is gone after 230 pt. Each row has its own, so rows next to each other stay apart.
struct SelectionGlow: View {
    @Environment(\.theme) private var theme

    var body: some View {
        GeometryReader { space in
            RadialGradient(
                stops: [.init(color: Theme.teal.opacity(theme.glow.0), location: 0), .init(color: Theme.teal.opacity(theme.glow.1), location: 0.391), .init(color: Theme.teal.opacity(0), location: 1)],
                center: UnitPoint(x: 5 / max(space.size.width, 1), y: 5 / max(space.size.height, 1)), startRadius: 0, endRadius: 230)
        }
    }
}
