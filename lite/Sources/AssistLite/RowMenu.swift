import AppKit
import LiteCore
import SwiftUI

/// Over each row, to open its menu. SwiftUI has menus too, but does not say when one opens, and the row has to be selected then.
struct MenuArea: NSViewRepresentable {
    var model: AppModel
    var row: Row

    final class Area: NSView {
        var menuOfRow: () -> NSMenu? = { nil }
        fileprivate var key: Key?
        static fileprivate(set) var openMenu: NSMenu?
        /// Every row's, to find the one of the selected row.
        fileprivate static let all = NSHashTable<Area>.weakObjects()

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

        /// Below the row, where it does not hide it.
        fileprivate func showBelow() {
            guard let menu = menuOfRow() else { return }
            scrollToVisible(bounds)
            Area.openMenu = menu
            menu.popUp(positioning: nil, at: NSPoint(x: 44, y: isFlipped ? bounds.maxY : bounds.minY), in: self)
            Area.openMenu = nil
        }
    }

    /// ⌘. opens the menu of the selected row, as a right-click would.
    static func show(_ key: Key) {
        guard Area.openMenu == nil, let area = Area.all.allObjects.first(where: { $0.key == key && $0.window != nil }) else { return }
        // Once the key is done with. Not from the main queue: it would stop while the menu is open.
        RunLoop.main.perform(inModes: [.default]) { MainActor.assumeIsolated { area.showBelow() } }
    }

    /// True while a menu is open. It takes the arrows, Enter and Delete, but macOS lets keys like ⌘C through to the list. They are for the row of the menu.
    static func press(_ event: NSEvent) -> Bool {
        guard let menu = Area.openMenu else { return false }
        if menu.performKeyEquivalent(with: event) { menu.cancelTracking() }
        return true
    }

    func makeNSView(context: Context) -> Area {
        let area = Area()
        Area.all.add(area)
        return area
    }

    func updateNSView(_ view: Area, context: Context) {
        view.key = row.id
        view.menuOfRow = { [model, row] in
            model.selected = .row(row.id)
            return model.menu(of: row)
        }
    }
}

/// The app, only so J and K move through a row's menu as they move through the list. An open menu reads each key here first, and would jump to an entry that starts with the letter.
final class App: NSApplication {
    override func nextEvent(matching mask: NSEvent.EventTypeMask, until expiration: Date?, inMode mode: RunLoop.Mode, dequeue: Bool) -> NSEvent? {
        let event = super.nextEvent(matching: mask, until: expiration, inMode: mode, dequeue: dequeue)
        guard MenuArea.Area.openMenu != nil, let event else { return event }
        return event.arrow ?? event
    }
}

extension NSEvent {
    /// J as ↓ and K as ↑.
    fileprivate var arrow: NSEvent? {
        guard type == .keyDown || type == .keyUp, modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock).isEmpty else { return nil }
        let arrows: [String: (code: UInt16, key: Int)] = ["j": (125, NSDownArrowFunctionKey), "k": (126, NSUpArrowFunctionKey)]
        guard let (code, key) = arrows[charactersIgnoringModifiers?.lowercased() ?? ""] else { return nil }
        let text = String(Character(UnicodeScalar(UInt16(key))!))
        return NSEvent.keyEvent(
            with: type, location: locationInWindow, modifierFlags: [.numericPad, .function], timestamp: timestamp, windowNumber: windowNumber, context: nil,
            characters: text, charactersIgnoringModifiers: text, isARepeat: isARepeat, keyCode: code)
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
        let rows = rows(for: row)
        for action in menuActions(on: row) {
            if action == .copyLink || action == .select || action == .unselect { menu.addItem(.separator()) }
            let word = rows.count > 1 ? selection.word(for: action, among: rows, nap: nap) : row.word(for: action, nap: nap)
            let item = menu.addItem(withTitle: word, action: #selector(Choice.pick), keyEquivalent: action.key.letter)
            item.keyEquivalentModifierMask = action.key.flags
            item.image = action.mark.image
            item.isEnabled = selection.allows(action, for: row, among: rows)
            let choice = Choice { [weak self] in self?.act(action, on: row) }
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
        case .select: (String(Character(UnicodeScalar(UInt16(NSRightArrowFunctionKey))!)), .command)
        case .unselect: (String(Character(UnicodeScalar(UInt16(NSLeftArrowFunctionKey))!)), .command)
        // Esc closes the menu first, so it cannot be this entry's key.
        case .unselectAll: ("", [])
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
        case .select, .unselect: .check
        case .unselectAll: .cross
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
