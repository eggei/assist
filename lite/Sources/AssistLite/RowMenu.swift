import AppKit
import LiteCore
import SwiftUI

/// Over each row, to open its menu. SwiftUI has menus too, but does not say when one opens, and the row has to be selected then.
struct MenuArea: NSViewRepresentable {
    var model: AppModel
    var row: Row

    final class Area: NSView {
        var menuOfRow: () -> NSMenu? = { nil }
        fileprivate static var openMenu: NSMenu?

        /// Only a right-click or a Control-click stops here. Everything else is for the row.
        override func hitTest(_ point: NSPoint) -> NSView? {
            guard let event = NSApp.currentEvent, event.type == .rightMouseDown || event.type == .leftMouseDown && event.modifierFlags.contains(.control) else { return nil }
            return super.hitTest(point)
        }

        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
        override func rightMouseDown(with event: NSEvent) { show(event) }
        override func mouseDown(with event: NSEvent) { show(event) }

        private func show(_ event: NSEvent) {
            guard let menu = menuOfRow() else { return }
            Area.openMenu = menu
            // Goes on when the menu is closed.
            NSMenu.popUpContextMenu(menu, with: event, for: self)
            Area.openMenu = nil
        }
    }

    /// True while a menu is open. It takes the arrows, Enter and Delete, but macOS lets keys like ⌘C through to the list. They are for the row of the menu.
    static func press(_ event: NSEvent) -> Bool {
        guard let menu = Area.openMenu else { return false }
        if menu.performKeyEquivalent(with: event) { menu.cancelTracking() }
        return true
    }

    func makeNSView(context: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context: Context) {
        view.menuOfRow = { [model, row] in
            model.selected = .row(row.id)
            return model.menu(of: row)
        }
    }
}

/// One entry of the menu. It keeps the row the menu opened on, also when the list changes behind it.
@MainActor
private final class Choice: NSObject {
    private let run: () -> Void

    init(_ run: @escaping () -> Void) { self.run = run }

    @objc func pick() { run() }
}

extension AppModel {
    fileprivate func menu(of row: Row) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        for action in actions(on: row) {
            if action == .copyLink { menu.addItem(.separator()) }
            let item = menu.addItem(withTitle: row.word(for: action, nap: nap), action: #selector(Choice.pick), keyEquivalent: action.key.letter)
            item.keyEquivalentModifierMask = action.key.flags
            item.image = action.mark.image
            item.isEnabled = row.allows(action)
            let choice = Choice { [weak self] in self?.run(action, on: row) }
            // The item does not hold its target.
            (item.target, item.representedObject) = (choice, choice)
        }
        return menu
    }
}

extension RowAction {
    /// The same keys work without the menu: see `AppModel.press`.
    fileprivate var key: (letter: String, flags: NSEvent.ModifierFlags) {
        switch self {
        case .open: ("\r", [])
        case .chat, .resume: ("\r", .command)
        case .snooze, .wake: ("\u{8}", .command)
        case .clear: ("\u{8}", [])
        case .copyLink: ("c", .command)
        case .openStack: ("\r", .shift)
        }
    }

    fileprivate var mark: Mark.Kind {
        switch self {
        case .open: .open
        case .chat, .resume: .comment
        case .snooze: .moon
        case .wake: .sun
        case .clear: .quiet
        case .copyLink: .chain
        case .openStack: .stack
        }
    }
}

extension Mark.Kind {
    /// For a menu, which colors it like its text.
    fileprivate var image: NSImage {
        let image = NSImage(size: NSSize(width: 14, height: 14), flipped: true) { rect in
            let path = NSBezierPath(cgPath: Mark(kind: self).path(in: rect).cgPath)
            path.lineWidth = 2 * rect.width / 24
            path.lineCapStyle = .round
            path.lineJoinStyle = .round
            path.stroke()
            return true
        }
        image.isTemplate = true
        return image
    }
}
