import Foundation

/// A chat about a PR that you started from the list.
public struct Chat: Codable, Hashable, Sendable {
    public var startedAt: Date
    /// Only Claude Code can be asked to go on with a chat.
    public var session: UUID?
    /// Claude Code finds a chat only from the folder it started in.
    public var folder: String?

    public init(startedAt: Date, session: UUID?, folder: String?) {
        self.startedAt = startedAt
        self.session = session
        self.folder = folder
    }

    /// Claude Code deletes chats after 30 days.
    static let keep: TimeInterval = 30 * 24 * 3600
}

/// The command from Settings that starts a chat.
public struct ChatCommand: Sendable {
    public static let standard = "claude"
    public let text: String

    public init(_ text: String) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        self.text = text.isEmpty ? ChatCommand.standard : text
    }

    /// True for Claude Code, unless the command picks a chat itself. Others have no known way to go on with a chat.
    public var resumes: Bool {
        let last = text.replacingOccurrences(of: "&&", with: ";").split(separator: ";").last ?? ""
        // Settings for one command come before it: NAME=value claude.
        let words = last.split(separator: " ").drop { $0.contains("=") && !$0.hasPrefix("-") }
        guard words.first?.split(separator: "/").last == "claude" else { return false }
        let own = ["--session-id", "--resume", "-r", "--continue", "-c", "--from-pr"]
        return !words.contains { word in own.contains { word == $0 || word.hasPrefix($0 + "=") } }
    }

    /// What to run, for your shell. The next one only runs when the one before it fails.
    public func lines(_ prompt: String, chat: Chat?, isAgain: Bool) -> [String] {
        let prompt = shellQuoted(prompt)
        guard resumes, let id = chat?.session?.uuidString.lowercased() else { return ["\(text) \(prompt)"] }
        let start = "\(text) --session-id \(id) \(prompt)"
        // You may have left before the first answer, and then there is nothing to go on with.
        return isAgain ? ["\(text) --resume \(id)", start] : [start]
    }
}

/// The link of the PR and, when it is in a stack, the links of the whole stack.
public func chatPrompt(_ url: URL, stack: [URL]) -> String {
    stack.count > 1 ? ([url.absoluteString, "", "Its stack, from the bottom:"] + stack.map(\.absoluteString)).joined(separator: "\n") : url.absoluteString
}

/// The script a terminal runs, in `folder`. `note` holds its process and terminal while the window is open.
public func chatScript(_ lines: [String], in folder: String, shell: String, note: String) -> String {
    """
    #!/bin/sh
    # Written by assist lite for one chat, and again for the next one.
    printf '%s %s\\n' "$$" "$(tty)" > \(shellQuoted(note))
    trap 'rm -f \(shellQuoted(note).replacingOccurrences(of: "'", with: "'\\''"))' EXIT
    trap : INT
    cd \(shellQuoted(folder)) && { \(lines.map { "\(shellQuoted(shell)) -lic \(shellQuoted($0))" }.joined(separator: " || ")); } || {
      printf '\\nThe chat ended with error %s. Press Return to close.' "$?"
      read -r _
    }

    """
}

/// One word for a shell, whatever is in it.
public func shellQuoted(_ text: String) -> String {
    let plain = Set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/._-+:@%")
    if !text.isEmpty, text.allSatisfy(plain.contains) { return text }
    return "'" + text.replacingOccurrences(of: "'", with: "'\\''") + "'"
}

/// Your own command for opening a terminal, with the script where `{chat}` is, or at the end.
public func terminalCommand(_ own: String, script: String) -> String {
    let own = own.trimmingCharacters(in: .whitespacesAndNewlines), script = shellQuoted(script)
    return own.contains("{chat}") ? own.replacingOccurrences(of: "{chat}", with: script) : "\(own) \(script)"
}

extension Snapshot {
    /// The links of the open PRs in the same stack, bottom first. Empty for a PR that stands alone.
    public func stack(of key: Key) -> [URL] {
        let places = stackPlaces(pulls[key.repo] ?? [])
        guard let id = places[key.number]?.id, let url = subjects[key]?.url else { return [] }
        return places.filter { $0.value.id == id }.sorted { ($0.value.position, $0.key) < ($1.value.position, $1.key) }
            .map { url.deletingLastPathComponent().appending(path: String($0.key)) }
    }
}
