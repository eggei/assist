import AppKit

let arguments = CommandLine.arguments.dropFirst()
let app = NSApplication.shared

@MainActor
final class Delegate: NSObject, NSApplicationDelegate {
    private var model: AppModel?
    private var windows: Windows?
    private var hotKey: HotKey?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let isFirst = !FileManager.default.fileExists(atPath: Saved.folder.path)
        let model = AppModel(), windows = Windows(model: model)
        let hotKey = HotKey { [weak windows] in windows?.toggle() }
        (self.model, self.windows, self.hotKey) = (model, windows, hotKey)
        model.useShortcut = { hotKey.use($0) }
        hotKey.use(model.shortcut)
        model.openAtLoginByDefault()
        model.start()
        // Show where it lives, once. A pinned list is always open.
        if isFirst || model.isPinned { model.open() }
    }

    /// Opened again from Finder or Spotlight.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        model?.open()
        return false
    }

    func applicationWillTerminate(_ notification: Notification) { model?.write() }
}

switch arguments.first {
case "--icon":
    // For script/bundle-lite.sh.
    guard let path = arguments.dropFirst().first, let icon = Hoop.appIcon() else { exit(1) }
    try icon.write(to: URL(fileURLWithPath: path))
case "--pictures":
    guard let path = arguments.dropFirst().first else { exit(1) }
    app.setActivationPolicy(.prohibited)
    try Pictures.write(to: URL(fileURLWithPath: path, isDirectory: true))
default:
    let delegate = Delegate()
    app.delegate = delegate
    app.setActivationPolicy(.accessory)
    // The app only holds its delegate weakly.
    withExtendedLifetime(delegate) { app.run() }
}
