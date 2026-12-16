import AppKit
import LiteCore
import UniformTypeIdentifiers

/// Where a chat opens.
enum TerminalChoice: Equatable {
    /// The app your Mac opens scripts with.
    case automatic
    case app(URL)
    case own

    init(_ saved: String?) {
        self = switch saved {
        case nil, "": .automatic
        case "own": .own
        case let path?: .app(URL(fileURLWithPath: path))
        }
    }

    var saved: String {
        switch self {
        case .automatic: ""
        case .own: "own"
        case .app(let url): url.path
        }
    }
}

/// Starts chats in a terminal, and finds the ones whose window is still open.
@MainActor
enum Terminal {
    struct Failure: Error { var text: String }

    /// The apps that say they run scripts, the one macOS uses first.
    static var installed: [URL] {
        let all = NSWorkspace.shared.urlsForApplications(toOpen: .unixExecutable).filter { $0.standardizedFileURL != Bundle.main.bundleURL.standardizedFileURL }
        guard let first = standard else { return all }
        return [first] + all.filter { $0 != first }
    }
    static var standard: URL? { NSWorkspace.shared.urlForApplication(toOpen: .unixExecutable) }
    static func name(_ app: URL) -> String { FileManager.default.displayName(atPath: app.path).replacingOccurrences(of: ".app", with: "") }

    /// Without a space in the path, so it also fits in a command of your own.
    private static var folder: URL {
        if ProcessInfo.processInfo.environment["ASSIST_LITE_HOME"] != nil { return Saved.folder.appending(path: "chats") }
        return URL.cachesDirectory.appending(path: "assist-lite/chats")
    }
    /// Without a dot, or macOS would not see a script in it. An owner never has two dashes. A chat about several PRs has all their numbers.
    private static func file(_ keys: [Key]) -> URL {
        folder.appending(path: "\(keys[0].repo.replacingOccurrences(of: "/", with: "--").replacingOccurrences(of: ".", with: "_"))-\(keys.map { String($0.number) }.joined(separator: "-"))")
    }
    private static func note(_ key: Key) -> URL { note([key]) }
    private static func note(_ keys: [Key]) -> URL { file(keys).appendingPathExtension("window") }

    // MARK: Starting

    /// One chat about `keys`, all of one repository.
    static func start(_ keys: [Key], _ lines: [String], title: String? = nil, folder: String, in choice: TerminalChoice, own: String) async throws {
        let script = file(keys)
        do {
            try FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            try chatScript(lines, in: folder, shell: CLI.shell, note: note(keys).path, title: title).write(to: script, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: script.path)
        } catch { throw Failure(text: "The chat’s script could not be saved.") }

        let app: URL
        switch choice {
        case .own:
            guard !own.trimmingCharacters(in: .whitespaces).isEmpty else { throw Failure(text: "The command that opens your terminal is empty.") }
            guard await CLI.launch(CLI.shell, ["-lc", terminalCommand(own, script: script.path)]) else { throw Failure(text: "The command that opens your terminal failed.") }
            return
        case .automatic:
            guard let found = standard else { throw Failure(text: "No terminal was found.") }
            app = found
        case .app(let url):
            guard FileManager.default.fileExists(atPath: url.path) else { throw Failure(text: "\(name(url)) is not installed anymore.") }
            app = url
        }
        // Ghostty asks before it opens a script, every time. Asked by AppleScript, it does not.
        if Bundle(url: app)?.bundleIdentifier == ghostty, await runs(inGhostty: script) { return }
        do {
            _ = try await NSWorkspace.shared.open([script], withApplicationAt: app, configuration: .init())
        } catch { throw Failure(text: "\(name(app)) didn’t open. Choose another terminal, or open \(name(app)) and try the chat again.") }
    }

    private static let ghostty = "com.mitchellh.ghostty"

    private static func runs(inGhostty script: URL) async -> Bool {
        await CLI.run(
            "/usr/bin/osascript",
            lines([
                "tell application id \"\(ghostty)\"", "set c to new surface configuration", "set command of c to \(quoted(shellQuoted(script.path)))",
                "if (count windows) > 0 then", "new tab in front window with configuration c", "else", "new window with configuration c", "end if", "activate", "end tell", "return \"yes\"",
            ]), seconds: 60) != nil
    }

    // MARK: Windows that are still open

    private struct Window {
        var process: pid_t
        var tty: String
    }

    static func isOpen(_ key: Key) -> Bool { window(key) != nil }

    /// What the script wrote down, unless its process is gone. A later one can have the same number, but it started after the note.
    private static func window(_ key: Key) -> Window? {
        let note = note(key)
        guard let words = try? String(contentsOf: note, encoding: .utf8).split(whereSeparator: \.isWhitespace), words.count > 1, let process = pid_t(words[0]),
            let written = (try? FileManager.default.attributesOfItem(atPath: note.path))?[.modificationDate] as? Date,
            let started = info(process)?.kp_proc.p_starttime, Double(started.tv_sec) <= written.timeIntervalSince1970
        else { return nil }
        return Window(process: process, tty: String(words[1]))
    }

    private static func info(_ process: pid_t) -> kinfo_proc? {
        var query = [CTL_KERN, KERN_PROC, KERN_PROC_PID, process], info = kinfo_proc(), size = MemoryLayout<kinfo_proc>.stride
        return sysctl(&query, 4, &info, &size, nil, 0) == 0 && size > 0 ? info : nil
    }

    /// The app the window belongs to: the first one above the script.
    private static func app(of process: pid_t) -> NSRunningApplication? {
        var process = process
        while process > 1 {
            if let app = NSRunningApplication(processIdentifier: process), app.bundleURL?.pathExtension == "app" { return app }
            guard let parent = info(process)?.kp_eproc.e_ppid else { return nil }
            process = parent
        }
        return nil
    }

    /// Brings the window of a chat to the front. False when it is closed.
    static func show(_ key: Key, else choice: TerminalChoice) async -> Bool {
        guard let window = window(key) else { return false }
        let running = app(of: window.process), chosen: URL? = if case .app(let url) = choice { url } else if choice == .automatic { standard } else { nil }
        guard let app = running?.bundleURL ?? chosen else { return true }
        if let script = focus(window.tty, in: Bundle(url: app)?.bundleIdentifier), await CLI.run("/usr/bin/osascript", lines(script), seconds: 60) == "yes" { return true }
        // Not a terminal we can ask for one window, or macOS does not let us.
        _ = try? await NSWorkspace.shared.openApplication(at: app, configuration: .init())
        return true
    }

    private static func focus(_ tty: String, in terminal: String?) -> [String]? {
        let tty = quoted(tty)
        return switch terminal {
        case ghostty:
            ["tell application id \"\(ghostty)\"", "repeat with t in terminals", "if tty of t is \(tty) then", "focus t", "activate", "return \"yes\"", "end if", "end repeat", "end tell"]
        case "com.apple.Terminal":
            [
                "tell application id \"com.apple.Terminal\"", "repeat with w in windows", "repeat with t in tabs of w", "if tty of t is \(tty) then", "set selected of t to true",
                "set index of w to 1", "activate", "return \"yes\"", "end if", "end repeat", "end repeat", "end tell",
            ]
        case "com.googlecode.iterm2":
            [
                "tell application id \"com.googlecode.iterm2\"", "repeat with w in windows", "repeat with t in tabs of w", "repeat with s in sessions of t", "if tty of s is \(tty) then",
                "select w", "select t", "select s", "activate", "return \"yes\"", "end if", "end repeat", "end repeat", "end repeat", "end tell",
            ]
        default: nil
        }
    }

    private static func lines(_ script: [String]) -> [String] { script.flatMap { ["-e", $0] } }
    private static func quoted(_ text: String) -> String { "\"\(text.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\""))\"" }
}
