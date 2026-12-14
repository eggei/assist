import Foundation
import LiteCore

/// Why a check did not work.
enum Trouble: Error, Equatable {
    case noCLI
    case signedOut
    case offline
    case limited(until: Date)
    case failed(String)
}

/// GitHub's REST API with the login of the GitHub CLI. The token stays in memory.
actor GitHub {
    private var token: String?
    /// Answers GitHub can confirm with "not modified", which costs nothing.
    private var known: [String: (tag: String, value: any Sendable)] = [:]
    /// Fewer than a tenth of the hour's requests are left.
    private(set) var isLow = false
    private let session: URLSession

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 20
        config.httpAdditionalHeaders = [
            "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28", "User-Agent": "assist-lite",
        ]
        config.urlCache = nil
        session = URLSession(configuration: config)
    }

    /// Reads a list and all its pages. When GitHub says it has not changed, gives what it said before.
    func list<T: Sendable>(_ path: String, pages: Int = 10, parse: @Sendable (Data) throws -> [T]) async throws -> [T] {
        let old = known[path]
        var answer = try await get(path, tag: old?.tag)
        if answer.status == 304, let value = old?.value as? [T] { return value }
        let tag = answer.headers["etag"]
        var all = try read(answer.data, parse)
        var page = 1
        while page < pages, let next = nextPage(answer.headers["link"]) {
            answer = try await get(next)
            all += try read(answer.data, parse)
            page += 1
        }
        known[path] = tag.map { ($0, all) }
        return all
    }

    func one<T: Sendable>(_ path: String, parse: @Sendable (Data) throws -> T) async throws -> T {
        try read(try await get(path).data, parse)
    }

    /// Forgets lists nobody asks for any more.
    func keep(_ wanted: (String) -> Bool) { known = known.filter { wanted($0.key) } }

    private func read<T>(_ data: Data, _ parse: (Data) throws -> T) throws -> T {
        do { return try parse(data) } catch { throw Trouble.failed("GitHub sent something unexpected.") }
    }

    private struct Answer {
        var status: Int
        var headers: [String: String]
        var data: Data
    }

    private func get(_ path: String, tag: String? = nil) async throws -> Answer {
        if token == nil { token = try await CLI.token() }
        let answer = try await send(path, tag: tag)
        guard answer.status == 401 else { return answer }
        // The login may have changed since. Ask the CLI once more.
        token = try await CLI.token()
        let again = try await send(path, tag: tag)
        if again.status == 401 {
            token = nil
            throw Trouble.signedOut
        }
        return again
    }

    private func send(_ path: String, tag: String?) async throws -> Answer {
        let url = path.hasPrefix("https://") ? URL(string: path) : URL(string: "https://api.github.com" + path)
        guard let url, url.host == "api.github.com" else { throw Trouble.failed("Bad address.") }
        var request = URLRequest(url: url)
        request.setValue("Bearer \(token ?? "")", forHTTPHeaderField: "Authorization")
        if let tag { request.setValue(tag, forHTTPHeaderField: "If-None-Match") }

        let data: Data, response: URLResponse
        do { (data, response) = try await session.data(for: request) } catch is CancellationError { throw CancellationError() } catch { throw Trouble.offline }
        guard let http = response as? HTTPURLResponse else { throw Trouble.offline }
        var headers: [String: String] = [:]
        for (name, value) in http.allHeaderFields { headers["\(name)".lowercased()] = "\(value)" }
        let limits = Limits(headers: headers)
        if limits.limit ?? 0 >= 1000 { isLow = limits.isLow }
        if let until = limits.blockedUntil(status: http.statusCode, now: .now) { throw Trouble.limited(until: until) }
        switch http.statusCode {
        case 200..<300, 304, 401: return Answer(status: http.statusCode, headers: headers, data: data)
        case 500...: throw Trouble.offline
        default: throw Trouble.failed("GitHub answered \(http.statusCode).")
        }
    }

    private func nextPage(_ link: String?) -> String? {
        link?.split(separator: ",").first { $0.contains("rel=\"next\"") }
            .flatMap { part in part.firstIndex(of: "<").flatMap { a in part.firstIndex(of: ">").map { String(part[part.index(after: a)..<$0]) } } }
    }
}

/// The GitHub CLI. An app opened from Finder does not get the terminal's PATH, so look where gh usually is.
enum CLI {
    static func token() async throws -> String {
        guard let gh = await path() else { throw Trouble.noCLI }
        guard let token = await run(gh, ["auth", "token", "--hostname", "github.com"]), !token.isEmpty else { throw Trouble.signedOut }
        return token
    }

    private static func path() async -> String? {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let usual = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "\(home)/.local/bin/gh", "/opt/local/bin/gh", "/run/current-system/sw/bin/gh"]
        if let found = usual.first(where: FileManager.default.isExecutableFile(atPath:)) { return found }
        // A login shell may print a greeting first.
        let said = await run(shell, ["-lc", "command -v gh"])?.split(separator: "\n").last.map(String.init)
        return said.flatMap { FileManager.default.isExecutableFile(atPath: $0) ? $0 : nil }
    }

    static var shell: String { ProcessInfo.processInfo.environment["SHELL"] ?? "/bin/zsh" }

    /// Starts a program that may stay open, such as a terminal. False when it fails right away.
    static func launch(_ program: String, _ arguments: [String]) async -> Bool {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                let process = Process(), ended = DispatchSemaphore(value: 0)
                process.executableURL = URL(fileURLWithPath: program)
                process.arguments = arguments
                process.standardOutput = FileHandle.nullDevice
                process.standardError = FileHandle.nullDevice
                process.standardInput = FileHandle.nullDevice
                process.terminationHandler = { _ in ended.signal() }
                guard (try? process.run()) != nil else { return done.resume(returning: false) }
                done.resume(returning: ended.wait(timeout: .now() + 5) == .timedOut || process.terminationStatus == 0)
            }
        }
    }

    /// What the program prints, or nil when it fails or takes too long.
    static func run(_ program: String, _ arguments: [String], seconds: Double = 10) async -> String? {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .utility).async {
                let process = Process(), pipe = Pipe()
                process.executableURL = URL(fileURLWithPath: program)
                process.arguments = arguments
                process.standardOutput = pipe
                process.standardError = FileHandle.nullDevice
                process.standardInput = FileHandle.nullDevice
                guard (try? process.run()) != nil else { return done.resume(returning: nil) }
                DispatchQueue.global().asyncAfter(deadline: .now() + seconds) { if process.isRunning { process.terminate() } }
                let data = pipe.fileHandleForReading.readDataToEndOfFile()
                process.waitUntilExit()
                let text = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                done.resume(returning: process.terminationStatus == 0 ? text : nil)
            }
        }
    }
}
