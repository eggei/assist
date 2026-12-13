import Foundation
import LiteCore

/// The last list and what you have seen of it, so a restart shows it right away.
struct Saved: Codable {
    var login: String?
    var snapshot = Snapshot()
    var memory = Memory()
    var checkedAt: Date?

    /// `ASSIST_LITE_HOME` moves it, for tests.
    static var folder: URL {
        if let path = ProcessInfo.processInfo.environment["ASSIST_LITE_HOME"] { return URL(fileURLWithPath: path, isDirectory: true) }
        return URL.applicationSupportDirectory.appending(path: "assist lite", directoryHint: .isDirectory)
    }

    private static var file: URL { folder.appending(path: "state.json") }

    static func load() -> Saved {
        (try? JSONDecoder().decode(Saved.self, from: Data(contentsOf: file))) ?? Saved()
    }

    func write() {
        try? FileManager.default.createDirectory(at: Saved.folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        try? JSONEncoder().encode(self).write(to: Saved.file, options: .atomic)
    }
}
