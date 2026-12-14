import Foundation
import Testing

@testable import LiteCore

private let start = Date(timeIntervalSince1970: 1_800_000_000)
private func at(_ minutes: Double) -> Date { start.addingTimeInterval(minutes * 60) }

/// Your own PRs, first looked at on minute 0.
private struct World {
    var snapshot = Snapshot()
    var memory = Memory()

    @discardableResult
    mutating func pull(_ number: Int, _ state: PullState = PullState(head: "a"), created: Double = -600) -> Key {
        let key = Key("acme/web", number)
        snapshot.mine.insert(key)
        snapshot.subjects[key] = Subject(
            key: key, title: "PR \(number)", author: Person("me"), url: URL(string: "https://github.com/acme/web/pull/\(number)")!, createdAt: at(created), updatedAt: at(-60))
        snapshot.details[key] = Details(readFor: at(-60))
        snapshot.states[key] = state
        return key
    }

    mutating func review(_ key: Key, _ minutes: Double, _ verdict: Verdict, by who: String = "lena") {
        let url = URL(string: "https://github.com/x#r\(Int(minutes))")!
        snapshot.details[key]!.reviews.append(Review(id: "r\(Int(minutes))", author: Person(who), verdict: verdict, at: at(minutes), url: url))
    }

    mutating func comment(_ key: Key, _ minutes: Double, by who: String = "priya", mentionsMe: Bool = false) {
        let url = URL(string: "https://github.com/x#c\(Int(minutes))")!
        snapshot.details[key]!.notes.append(Note(id: "c\(Int(minutes))", author: Person(who), at: at(minutes), url: url, mentionsMe: mentionsMe))
    }

    @discardableResult
    mutating func refresh(_ minutes: Double = 0) -> Board {
        memory.take(snapshot, now: at(minutes))
        return board
    }

    var board: Board { Board(snapshot, memory: memory, me: "Me") }
    var reasons: [String] { board.news.compactMap { $0.reason?.text } }
    func standing(_ key: Key) -> String? { (board.news + board.mine.flatMap(\.rows)).first { $0.id == key }?.standing?.text }
}

@Suite struct NewsOnYourPulls {
    @Test func theFirstLookHasNoNews() {
        var world = World()
        let key = world.pull(1, PullState(head: "a", merge: .conflicts, checks: .failed))
        world.review(key, -20, .approved)
        world.comment(key, -10)
        let board = world.refresh()
        #expect(board.news.isEmpty)
        #expect(board.count == 0)
        #expect(board.mine.map(\.id) == [key])
    }

    @Test func reviewsAndCommentsAreNews() {
        var world = World()
        let (one, two, three) = (world.pull(1), world.pull(2), world.pull(3))
        world.refresh()
        world.review(one, 1, .approved)
        world.review(two, 2, .changesRequested, by: "tomas")
        world.comment(three, 3)
        let board = world.refresh(5)
        #expect(world.reasons == ["New comment from priya", "tomas asked for changes", "lena approved"])
        #expect(board.count == 3)
        #expect(board.waiting.isEmpty)
        #expect(board.mine.isEmpty)
        #expect(board.news.compactMap(\.url.fragment) == ["c3", "r2", "r1"])
    }

    @Test func oneRowSaysWhatAsksMost() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.comment(key, 1)
        world.comment(key, 2, by: "omar")
        world.refresh(3)
        #expect(world.reasons == ["New comments from priya and omar"])
        world.review(key, 4, .approved)
        world.refresh(5)
        #expect(world.reasons == ["lena approved"])
        world.snapshot.states[key]!.checks = .failed
        world.refresh(6)
        #expect(world.reasons == ["Checks failed"])
        world.review(key, 7, .changesRequested, by: "tomas")
        world.refresh(8)
        #expect(world.reasons == ["tomas asked for changes"])
        world.memory.open(world.board.news[0], in: world.snapshot)
        #expect(world.reasons.isEmpty, "opening it once answers all of them")
        #expect(world.board.mine.map(\.id) == [key])
    }

    @Test func commitsBotsAndYourOwnWordsAreNoNews() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.snapshot.subjects[key]!.updatedAt = at(5)
        world.snapshot.states[key]!.head = "b"
        world.comment(key, 1, by: "ci[bot]")
        world.review(key, 2, .approved, by: "helper[bot]")
        world.comment(key, 3, by: "me")
        world.refresh(6)
        #expect(world.reasons.isEmpty)
    }

    @Test func yourReplyAnswersWhatCameBefore() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.comment(key, 1)
        world.comment(key, 2, by: "me")
        world.refresh(3)
        #expect(world.reasons.isEmpty)
        world.snapshot.details[key]!.reviews.append(Review(id: "r9", author: Person("omar"), verdict: .commented, at: at(9), url: URL(string: "https://github.com/x#r9")!))
        world.comment(key, 1.5, by: "omar")
        world.refresh(10)
        #expect(world.reasons == ["New comment from omar"], "comments on lines were written before, but sent now")
        #expect(world.board.news[0].url.fragment == "r9")
    }

    @Test func aMentionOnYourPullStaysThere() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.comment(key, 1, mentionsMe: true)
        world.snapshot.mentioned.insert(key)
        let board = world.refresh(2)
        #expect(board.attention.isEmpty)
        #expect(world.reasons == ["priya mentioned you in a comment"])
        #expect(board.count == 1)
    }

    @Test func failedChecksAreNewsOncePerCommit() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.snapshot.states[key]!.checks = .failed
        world.refresh(1)
        #expect(world.reasons == ["Checks failed"])
        #expect(world.board.news[0].url.path == "/acme/web/pull/1/checks")
        world.memory.open(world.board.news[0], in: world.snapshot)
        world.refresh(2)
        #expect(world.reasons.isEmpty)
        #expect(world.standing(key) == "Checks failed")
        world.snapshot.states[key]!.head = "b"
        world.refresh(3)
        #expect(world.reasons == ["Checks failed"])
        world.snapshot.states[key]!.checks = .running
        world.refresh(4)
        #expect(world.reasons.isEmpty, "a new run takes it back")
    }

    @Test func aFailureIsNoNewsBeforeCIIsDone() {
        var world = World()
        let key = world.pull(1, PullState(head: "a", merge: .blocked))
        world.refresh()
        world.snapshot.states[key]!.checks = .verdict([.passed, .failed, .running])
        world.refresh(1)
        #expect(world.reasons.isEmpty)
        #expect(world.standing(key) == "Checks running")
        world.snapshot.states[key]!.checks = .verdict([.passed, .failed, .passed])
        world.refresh(2)
        #expect(world.reasons == ["Checks failed"])
    }

    @Test func conflictsNameTheBranch() {
        var world = World()
        let key = world.pull(1, PullState(head: "a", base: "develop"))
        world.refresh()
        world.snapshot.states[key]!.merge = .conflicts
        let row = world.refresh(1).news.first
        #expect(row?.reason?.text == "Conflicts with develop")
        #expect(row?.status == nil, "the reason says it already")
    }

    @Test func aWithdrawnReviewIsNoNews() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        world.review(key, 1, .approved)
        world.review(key, 2, .dismissed)
        world.refresh(3)
        #expect(world.reasons.isEmpty)
    }

    @Test func eachPieceOfNewsGlowsOnce() {
        var world = World()
        let key = world.pull(1)
        world.refresh()
        func fresh(_ minutes: Double) -> Int {
            let board = world.refresh(minutes)
            return world.memory.announce(board).count
        }
        world.comment(key, 1)
        var counts = [fresh(2), fresh(3)]
        world.comment(key, 4)
        counts.append(fresh(5))
        #expect(counts == [1, 0, 1])
    }
}

@Suite struct Standings {
    private func text(_ state: PullState, _ reviews: [(String, Verdict)] = []) -> String {
        let url = URL(string: "https://github.com")!
        return Standing(state, reviews: reviews.enumerated().map { Review(id: "r\($0)", author: Person($1.0), verdict: $1.1, at: at(Double($0)), url: url) }).text
    }

    @Test func eachState() {
        #expect(text(PullState(isDraft: true, head: "a", checks: .failed)) == "Draft")
        #expect(text(PullState(head: "a", merge: .ready), [("lena", .approved)]) == "Ready to merge")
        #expect(text(PullState(head: "a", merge: .blocked), [("lena", .approved)]) == "Approved")
        #expect(text(PullState(head: "a", asked: ["priya", "omar"], merge: .ready)) == "Waiting for priya and omar")
        #expect(text(PullState(head: "a", asked: ["priya", "omar", "web"])) == "Waiting for priya and 2 others")
        #expect(text(PullState(head: "a"), [("lena", .approved), ("sam", .changesRequested)]) == "Changes requested")
        #expect(text(PullState(head: "a", merge: .ready)) == "Ready to merge")
        #expect(text(PullState(head: "a", merge: .blocked, checks: .running)) == "Checks running")
        #expect(text(PullState(head: "a", merge: .blocked)) == "No reviewer yet")
    }

    @Test func theLastWordCounts() {
        #expect(text(PullState(head: "a"), [("lena", .changesRequested), ("Lena", .approved), ("lena", .commented)]) == "Approved")
        #expect(text(PullState(head: "a", asked: ["Lena"]), [("lena", .changesRequested)]) == "Waiting for Lena", "asked again, so the old answer is gone")
    }
}

@Suite struct YourStacks {
    @Test func theRestKeepsItsStacks() {
        var world = World()
        for number in 1...3 { world.pull(number) }
        world.pull(9)
        world.snapshot.pulls["acme/web"] = (1...3).map { PullRef($0, base: $0 == 1 ? "main" : "b\($0 - 1)", head: "b\($0)") } + [PullRef(9, base: "main", head: "x")]
        world.refresh()
        #expect(world.board.mine.map { $0.rows.map(\.id.number) } == [[3, 2, 1], [9]])
        world.comment(Key("acme/web", 2), 1)
        let board = world.refresh(2)
        #expect(board.news.map(\.id.number) == [2])
        #expect(board.mine[0].rows.map(\.id.number) == [3, 1])
        #expect(!board.mine[0].isWhole)
    }
}

@Suite struct OlderSavedLists {
    @Test func openWithoutYourPulls() throws {
        var world = World()
        world.snapshot.requested.insert(world.pull(1))
        world.refresh()
        func strip(_ value: some Encodable, _ names: [String]) throws -> Data {
            var all = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as! [String: Any]
            for name in names { #expect(all.removeValue(forKey: name) != nil) }
            return try JSONSerialization.data(withJSONObject: all)
        }
        let memory = try JSONDecoder().decode(Memory.self, from: strip(world.memory, ["mineSince", "problems", "snoozed", "woken", "chats"]))
        #expect(memory.startedAt == world.memory.startedAt)
        #expect(memory.mineSince == nil)
        #expect(memory.snoozed.isEmpty && memory.chats.isEmpty)
        let snapshot = try JSONDecoder().decode(Snapshot.self, from: strip(world.snapshot, ["mine", "states"]))
        #expect(snapshot.requested == world.snapshot.requested)
        #expect(try JSONDecoder().decode(Details.self, from: strip(Details(readFor: at(0)), ["reviews"])).readFor == at(0))
    }
}

@Suite struct PullAnswers {
    @Test func state() throws {
        let json = #"{"draft":false,"mergeable_state":"dirty","head":{"ref":"x","sha":"abc"},"base":{"ref":"main","sha":"def"},"requested_reviewers":[{"login":"omar"}],"requested_teams":[{"slug":"web"}]}"#
        #expect(try GitHubJSON.state(Data(json.utf8)) == PullState(head: "abc", asked: ["omar", "web"], merge: .conflicts))
    }

    @Test func checks() throws {
        func suite(_ app: String, _ status: String, _ conclusion: String?, runs: Int) -> String {
            #"{"app":{"slug":"\#(app)"},"status":"\#(status)","conclusion":\#(conclusion.map { "\"\($0)\"" } ?? "null"),"latest_check_runs_count":\#(runs)}"#
        }
        let suites = [
            suite("github-actions", "completed", "success", runs: 3), suite("github-actions", "in_progress", nil, runs: 4),
            suite("github-actions", "completed", "failure", runs: 11), suite("github-actions", "completed", "cancelled", runs: 11),
            suite("vercel", "queued", nil, runs: 0), suite("github-actions", "queued", nil, runs: 0),
        ]
        let answer = #"{"total_count":6,"check_suites":[\#(suites.joined(separator: ","))]}"#
        #expect(try GitHubJSON.checkSuites(Data(answer.utf8)) == [.passed, .running, .failed, .passed, .running], "an app that never reports is left out")
        let old = #"{"state":"pending","statuses":[{"state":"success"},{"state":"pending"},{"state":"error"}]}"#
        #expect(try GitHubJSON.statuses(Data(old.utf8)) == [.passed, .running, .failed])
    }

    @Test func oneResultForAllRuns() {
        #expect(PullState.Checks.verdict([.passed, .failed, .running]) == .running)
        #expect(PullState.Checks.verdict([.passed, .failed]) == .failed)
        #expect(PullState.Checks.verdict([.passed, .passed]) == .passed)
        #expect(PullState.Checks.verdict([]) == PullState.Checks.none)
    }
}
