import AppKit
import Carbon.HIToolbox

/// A key with modifiers that works in any app.
struct Shortcut: Codable, Equatable {
    var code: UInt16
    /// `NSEvent.ModifierFlags`, only the four real ones.
    var flags: UInt
    var name: String

    static let standard = Shortcut(code: UInt16(kVK_ANSI_P), flags: NSEvent.ModifierFlags([.control, .option, .command]).rawValue, name: "P")
    static let modifiers: NSEvent.ModifierFlags = [.control, .option, .shift, .command]

    private var set: NSEvent.ModifierFlags { NSEvent.ModifierFlags(rawValue: flags) }

    /// In the order macOS writes them.
    var keys: [String] {
        [(NSEvent.ModifierFlags.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")].filter { set.contains($0.0) }.map(\.1) + [name]
    }

    var carbonFlags: Int {
        (set.contains(.control) ? controlKey : 0) | (set.contains(.option) ? optionKey : 0) | (set.contains(.shift) ? shiftKey : 0) | (set.contains(.command) ? cmdKey : 0)
    }

    /// Nil for a key that cannot be shown or used.
    init?(_ event: NSEvent) {
        let names = [kVK_Space: "Space", kVK_Return: "↵", kVK_Tab: "⇥", kVK_Delete: "⌫", kVK_LeftArrow: "←", kVK_RightArrow: "→", kVK_UpArrow: "↑", kVK_DownArrow: "↓"]
        let typed = event.characters(byApplyingModifiers: [])?.uppercased() ?? ""
        guard let name = names[Int(event.keyCode)] ?? typed.first.flatMap({ $0.isLetter || $0.isNumber || $0.isPunctuation || $0.isSymbol ? String($0) : nil }) else { return nil }
        self.init(code: event.keyCode, flags: event.modifierFlags.intersection(Shortcut.modifiers).rawValue, name: name)
    }

    init(code: UInt16, flags: UInt, name: String) {
        self.code = code
        self.flags = flags
        self.name = name
    }

    /// Why these keys cannot be used, or nil.
    var problem: String? {
        let keys = keys.joined()
        if self.keys.count < 3 || !(set.contains(.control) || set.contains(.command)) { return "Apps use **\(keys)** themselves. Add ⌃ or ⌥." }
        if isTakenByMac { return "macOS uses **\(keys)** itself. Try other keys." }
        return nil
    }

    private var isTakenByMac: Bool {
        var list: Unmanaged<CFArray>?
        guard CopySymbolicHotKeys(&list) == noErr, let all = list?.takeRetainedValue() as? [[String: Any]] else { return false }
        return all.contains {
            $0[kHISymbolicHotKeyEnabled as String] as? Bool == true && $0[kHISymbolicHotKeyCode as String] as? Int == Int(code)
                && $0[kHISymbolicHotKeyModifiers as String] as? Int == carbonFlags
        }
    }
}

/// Registers one shortcut with macOS. Needs no permission.
@MainActor
final class HotKey {
    private var key: EventHotKeyRef?
    private static var press: (@MainActor () -> Void)?

    init(press: @escaping @MainActor () -> Void) {
        HotKey.press = press
        var kind = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(GetApplicationEventTarget(), { _, _, _ in
            MainActor.assumeIsolated { HotKey.press?() }
            return noErr
        }, 1, &kind, nil, nil)
    }

    /// False when macOS refuses.
    @discardableResult
    func use(_ shortcut: Shortcut?) -> Bool {
        if let key { UnregisterEventHotKey(key) }
        key = nil
        guard let shortcut else { return true }
        let id = EventHotKeyID(signature: 0x6173_6c74, id: 1)
        return RegisterEventHotKey(UInt32(shortcut.code), UInt32(shortcut.carbonFlags), id, GetApplicationEventTarget(), 0, &key) == noErr
    }
}
