import LiteCore
import SwiftUI

/// A row that opens with a click, and shows what else you can do with it with a right-click.
struct ActionRow<Content: View>: View {
    var model: AppModel
    var row: Row
    @ViewBuilder var content: Content
    @Environment(\.theme) private var theme
    private var isSelected: Bool { model.selected == .row(row.id) }

    var body: some View {
        Button { model.run(.open, on: row) } label: {
            content.contentShape(.rect)
                .background(isSelected ? theme.selected : .clear, in: .rect(cornerRadius: 8))
        }
        .buttonStyle(.plain).help(row.subject.key.description)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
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

/// Selecting with the pointer, but not when the list scrolls under a pointer at rest.
struct Selects: ViewModifier {
    var model: AppModel
    var stop: Stop
    @MainActor private static var last = NSPoint.zero

    func body(content: Content) -> some View {
        content.onContinuousHover { phase in
            guard case .active = phase else { return }
            let now = NSEvent.mouseLocation
            if now != Selects.last, model.selected != stop { model.selected = stop }
            Selects.last = now
        }
    }
}
