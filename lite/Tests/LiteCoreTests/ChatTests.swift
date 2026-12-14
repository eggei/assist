import Foundation
import Testing

@testable import LiteCore

private let link = URL(string: "https://github.com/acme/web/pull/2")!
private let id = UUID(uuidString: "0B5C1F6E-8E0A-4E7E-9B57-1D8D6E0C7A11")!
private let chat = Chat(startedAt: Date(timeIntervalSince1970: 0), session: id, folder: "/tmp")

/// What the shell makes of it.
private func run(_ program: String, _ arguments: [String]) throws -> String {
    let process = Process(), pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: program)
    process.arguments = arguments
    process.standardOutput = pipe
    process.standardInput = FileHandle.nullDevice
    try process.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return String(decoding: data, as: UTF8.self)
}

@Suite struct Chats {
    @Test func claudeWaitsForYou() {
        #expect(chatPrompt(link, stack: nil) == """
            Context only. Reply "OK" and wait for my instructions.

            https://github.com/acme/web/pull/2
            """)
    }

    @Test func aStackIsOnlyItsNumber() {
        var snapshot = Snapshot()
        snapshot.pulls["acme/web"] = [PullRef(1, base: "main", head: "b1", stack: 7), PullRef(2, base: "b1", head: "b2", stack: 7), PullRef(3, base: "b2", head: "b3")]
        #expect(snapshot.stack(of: Key("acme/web", 3)) == nil)
        #expect(snapshot.stack(of: Key("acme/api", 2)) == nil)
        #expect(chatPrompt(link, stack: snapshot.stack(of: Key("acme/web", 2))) == """
            Context only. Reply "OK" and wait for my instructions.

            https://github.com/acme/web/pull/2

            It is part of the stack #7.
            """)
    }

    @Test func claudeGoesOnWithItsChat() {
        let command = ChatCommand("claude --model opus")
        let start = "claude --model opus --session-id 0b5c1f6e-8e0a-4e7e-9b57-1d8d6e0c7a11 'a b'"
        #expect(command.lines("a b", chat: chat, isAgain: false) == [start])
        #expect(command.lines("a b", chat: chat, isAgain: true) == ["claude --model opus --resume 0b5c1f6e-8e0a-4e7e-9b57-1d8d6e0c7a11", start])
    }

    @Test func othersStartAgain() {
        #expect(ChatCommand(" codex ").lines("a b", chat: chat, isAgain: true) == ["codex 'a b'"])
        #expect(ChatCommand("  ").text == "claude")
    }

    @Test(arguments: [
        ("claude", true), ("/opt/homebrew/bin/claude --verbose", true), ("CLAUDE_CONFIG_DIR=~/.work claude", true), ("cd ~/dev && claude", true),
        ("codex", false), ("claude --continue", false), ("claude --resume=abc", false), ("cd claude && codex", false), ("my-claude", false),
    ])
    func whoResumes(_ command: String, _ resumes: Bool) { #expect(ChatCommand(command).resumes == resumes) }

    @Test(arguments: ["plain", "two words", "it's", "$(echo no) `no` \"x\"", "a\n\nb", "", "~"])
    func quotingSurvivesTheShell(_ text: String) throws {
        #expect(try run("/bin/sh", ["-c", "printf %s \(shellQuoted(text))"]) == text)
    }

    @Test func theScriptRunsTheNextLineOnlyAfterAFailure() throws {
        let note = FileManager.default.temporaryDirectory.appending(path: "assist lite's note \(UUID())").path
        func said(_ lines: [String]) throws -> String { try run("/bin/sh", ["-c", chatScript(lines, in: folder, shell: "/bin/bash", note: note)]) }
        let folder = FileManager.default.temporaryDirectory.appending(path: "it's a repo \(UUID())").path
        // Which error depends on the shell: 1 on a Mac, 2 on Linux.
        let gone = try said(["echo one"])
        #expect(gone.contains("ended with error "), "the folder is gone")
        #expect(!gone.contains("one\n"), "nothing runs in another folder")
        try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(atPath: folder) }
        #expect(try said(["pwd"]).contains(folder))
        #expect(try said(["echo one", "echo two"]).contains("one\n") == true)
        #expect(try said(["echo one", "echo two"]).contains("two") == false)
        #expect(try said(["false", "echo two"]).contains("two\n") == true)
        #expect(try said(["exit 7"]).contains("ended with error 7"))
        #expect(!FileManager.default.fileExists(atPath: note), "gone when the window closes")
    }

    @Test(arguments: [
        ("git@github.com:Acme/web.git", true), ("https://github.com/acme/web", true), ("https://github.com/acme/web.git/", true), ("ssh://git@github.com/acme/web.git", true),
        ("git@github-work:acme/web.git", true), ("git@github.com:acme/web-app.git", false), ("git@github.com:dana/web.git", false), ("web", false), ("", false),
    ])
    func whichRepository(_ remote: String, _ isIt: Bool) { #expect(isRepo("acme/web", [remote]) == isIt) }

    @Test func assistKnowsItsFolders() {
        #expect(watchedFolders("repos = [\n    \"/a/b\",\n    # old\n    '/c d',\n]\npoll = [\"x\"]\n") == ["/a/b", "/c d"])
        #expect(watchedFolders(#"repos = ["/a \"b\"]"]"#) == [#"/a "b"]"#])
        #expect(watchedFolders("repos = []\nother = [\"/a\"]").isEmpty)
        #expect(watchedFolders("active_repo = \"/a\"").isEmpty)
    }

    @Test func aChatFromBeforeFoldersStillLoads() throws {
        let old = try JSONDecoder().decode(Chat.self, from: Data(#"{"startedAt": 0, "session": "0B5C1F6E-8E0A-4E7E-9B57-1D8D6E0C7A11"}"#.utf8))
        #expect(old.session == id)
        #expect(old.folder == nil)
    }

    @Test func yourOwnTerminalCommand() {
        #expect(terminalCommand("wezterm start -- {chat}", script: "/tmp/a") == "wezterm start -- /tmp/a")
        #expect(terminalCommand("kitty ", script: "/tmp/a b") == "kitty '/tmp/a b'")
    }
}
