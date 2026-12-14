import Foundation
import LiteCore

/// Asks GitHub what is waiting. Uses the search and REST counters only: `gh` and assist spend the
/// GraphQL one.
actor Checker {
    struct Result: Sendable {
        var login: String
        var snapshot: Snapshot
        /// When you last read items on GitHub itself.
        var read: [Key: Date]
        var isLow: Bool
    }

    private let github = GitHub()
    private var login: String?
    private var snapshot: Snapshot
    private var read: [Key: Date] = [:]
    private var pullsAt: [String: Date] = [:]
    private var statesAt: [Key: Date] = [:]
    private var inboxAt = Date.distantPast

    init(login: String?, snapshot: Snapshot) {
        self.login = login
        self.snapshot = snapshot
    }

    private var asked = false

    /// `floor`: comments older than this do not matter.
    func check(floor: Date) async throws -> Result {
        // The login is asked for once, and again after it stopped working.
        if !asked {
            let now = try await github.one("/user", parse: GitHubJSON.login)
            if now != login { snapshot = Snapshot() }
            login = now
            asked = true
        }
        do { return try await look(floor: floor, me: login ?? "") } catch Trouble.signedOut {
            asked = false
            throw Trouble.signedOut
        }
    }

    private func look(floor: Date, me: String) async throws -> Result {
        var next = snapshot
        next.requested = try await search("is:open is:pr user-review-requested:@me archived:false", before: snapshot.requested, into: &next, me: me)
        next.reviewed = try await search("is:open is:pr reviewed-by:@me -author:@me archived:false", before: snapshot.reviewed, into: &next, me: me)
        next.mentioned = try await search("is:open mentions:@me archived:false", before: snapshot.mentioned, into: &next, me: me)
        next.mine = try await search("is:open is:pr author:@me archived:false", before: snapshot.mine, into: &next, me: me)
        next.forgetRest()

        let subjects = next.needDetails(since: floor).compactMap { next.subjects[$0] }
        try await each(subjects) { try await self.details(of: $0, me: me) } take: { subject, details in
            next.details[subject.key] = details
            // Kept even if a later request fails.
            snapshot.details[subject.key] = details
            statesAt[subject.key] = nil
        }
        try await readStates(into: &next)

        // Stacks: only repos with PRs on the list, every few minutes.
        for repo in Set(next.requested.union(next.reviewed).union(next.mine).map(\.repo)).sorted() {
            let isNew = next.requested.union(next.mine).contains { key in key.repo == repo && !snapshot.requested.contains(key) && !snapshot.mine.contains(key) }
            guard isNew || Date.now.timeIntervalSince(pullsAt[repo] ?? .distantPast) > Pace.pulls else { continue }
            let path = "/repos/\(repo)/pulls?state=open&sort=updated&direction=desc&per_page=100"
            if let pulls = try await optional({ try await self.github.list(path, pages: 5, parse: GitHubJSON.pulls) }) { next.pulls[repo] = pulls }
            pullsAt[repo] = .now
        }

        if Date.now.timeIntervalSince(inboxAt) > Pace.inbox - 5 {
            // A whole day, so the address stays the same and GitHub can answer "not modified".
            let day = Date(timeIntervalSince1970: (floor.timeIntervalSince1970 / 86400).rounded(.down) * 86400).formatted(.iso8601)
            let path = "/notifications?all=true&participating=true&per_page=50&since=\(day)"
            let times = try await optional { try await self.github.list(path, pages: 2) { data in try GitHubJSON.readTimes(data).map { ($0.key, $0.value) } } }
            for (key, at) in times ?? [] { read[key] = at }
            inboxAt = .now
        }

        snapshot = next
        let keys = next.keys
        read = read.filter { keys.contains($0.key) }
        statesAt = statesAt.filter { next.mine.contains($0.key) }
        pullsAt = pullsAt.filter { next.pulls[$0.key] != nil }
        await github.keep { path in path.hasPrefix("/notifications") || keys.contains { path.hasPrefix("/repos/\($0.repo)/") } }
        return Result(login: me, snapshot: next, read: read, isLow: await github.isLow)
    }

    /// Checks and conflicts of your own PRs. They change without an update of the PR, so quiet PRs are asked in turns.
    private func readStates(into next: inout Snapshot) async throws {
        let moved = next.mine.filter { statesAt[$0] == nil }
        let isLow = await github.isLow
        let quiet = next.mine.filter { statesAt[$0].map { Date.now.timeIntervalSince($0) > Pace.states } ?? false }
            .sorted { statesAt[$0]! < statesAt[$1]! }.prefix(isLow ? 2 : max(5, next.mine.count / 3))
        try await each(Array(moved) + quiet) { try await self.state(of: $0) } take: { key, found in
            statesAt[key] = .now
            guard var state = found else { return }
            if state.merge == .unknown {
                // GitHub is still working it out. Ask again at the next check.
                statesAt[key] = .now.addingTimeInterval(25 - Pace.states)
                state.merge = next.states[key]?.merge ?? .unknown
            }
            next.states[key] = state
            // Kept even if a later request fails.
            snapshot.states[key] = state
        }
    }

    /// Four at a time: your own PRs can be many, and GitHub allows a hundred requests at once.
    private func each<Item: Sendable, Found: Sendable>(
        _ items: [Item], _ read: @escaping @Sendable (Item) async throws -> Found, take: (Item, Found) -> Void
    ) async throws {
        try await withThrowingTaskGroup(of: (Item, Found).self) { group in
            var rest = items[...]
            func start() {
                guard let item = rest.popFirst() else { return }
                group.addTask { (item, try await read(item)) }
            }
            for _ in 0..<4 { start() }
            while let (item, found) = try await group.next() {
                take(item, found)
                start()
            }
        }
    }

    private func state(of key: Key) async throws -> PullState? {
        guard var state = try await optional({ try await self.github.list("/repos/\(key.repo)/pulls/\(key.number)") { [try GitHubJSON.state($0)] } })?.first else { return nil }
        let commit = "/repos/\(key.repo)/commits/\(state.head)"
        let suites = try await optional { try await self.github.list(commit + "/check-suites?per_page=100", pages: 3, parse: GitHubJSON.checkSuites) }
        let statuses = try await optional { try await self.github.list(commit + "/status?per_page=100", pages: 1, parse: GitHubJSON.statuses) }
        state.checks = .verdict((suites ?? []) + (statuses ?? []))
        return state
    }

    private func search(_ query: String, before: Set<Key>, into next: inout Snapshot, me: String) async throws -> Set<Key> {
        let q = query.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
        let found = try await github.one("/search/issues?q=\(q)&sort=updated&per_page=100") { try GitHubJSON.search($0, me: me) }
        for subject in found.subjects { next.subjects[subject.key] = subject }
        let keys = Set(found.subjects.map(\.key))
        return found.isPartial ? keys.union(before) : keys
    }

    private func details(of subject: Subject, me: String) async throws -> Details {
        let key = subject.key
        var details = Details(readFor: subject.updatedAt)
        let comments: @Sendable (Data) throws -> [Note] = { try GitHubJSON.comments($0, me: me) }
        details.notes = try await optional { try await self.github.list("/repos/\(key.repo)/issues/\(key.number)/comments?per_page=100", parse: comments) } ?? []
        guard subject.isPull else { return details }
        details.notes += try await optional { try await self.github.list("/repos/\(key.repo)/pulls/\(key.number)/comments?per_page=100", parse: comments) } ?? []
        let reviews = try await optional {
            try await self.github.list("/repos/\(key.repo)/pulls/\(key.number)/reviews?per_page=100") { [try GitHubJSON.reviews($0, me: me)] }
        }
        for page in reviews ?? [] {
            details.myReviews += page.mine
            if subject.author.isSame(as: me) { details.reviews += page.others }
            details.notes += page.notes
        }
        return details
    }

    /// Nil when GitHub refuses this one request, such as for an organization that blocks the login.
    private func optional<T: Sendable>(_ request: @Sendable () async throws -> T) async throws -> T? {
        do { return try await request() } catch Trouble.failed { return nil }
    }
}
