import Foundation
import Testing

@testable import LiteCore

private let start = Date(timeIntervalSince1970: 1_800_000_000)
private func at(_ minutes: Double) -> Date { start.addingTimeInterval(minutes * 60) }

/// GitHub as assist lite last saw it, and what you have seen of it.
private struct World {
    var snapshot = Snapshot()
    var memory = Memory()

    @discardableResult
    mutating func add(_ number: Int, updated: Double = -60, created: Double = -600, author: String = "dana", mentionsMe: Bool = false, isPull: Bool = true) -> Key {
        let key = Key("acme/web", number)
        let url = URL(string: "https://github.com/acme/web/pull/\(number)")!
        snapshot.subjects[key] = Subject(
            key: key, title: "PR \(number)", author: Person(author), url: url, isPull: isPull, createdAt: at(created), updatedAt: at(updated), mentionsMe: mentionsMe)
        snapshot.details[key] = Details(readFor: at(updated))
        return key
    }

    @discardableResult
    mutating func request(_ number: Int, updated: Double = -60) -> Key {
        let key = add(number, updated: updated)
        snapshot.requested.insert(key)
        return key
    }

    @discardableResult
    mutating func reviewedPull(_ number: Int, _ verdict: Verdict = .approved, reviewed: Double = -100) -> Key {
        let key = add(number, updated: reviewed)
        snapshot.reviewed.insert(key)
        snapshot.details[key]?.myReviews = [MyReview(verdict, at: at(reviewed))]
        return key
    }

    mutating func comment(_ key: Key, _ minutes: Double, by who: String = "dana", mentionsMe: Bool = false) {
        let id = "c\(Int(minutes))"
        snapshot.details[key]!.notes.append(
            Note(id: id, author: Person(who), at: at(minutes), url: URL(string: "https://github.com/x#\(id)")!, mentionsMe: mentionsMe))
        snapshot.subjects[key]!.updatedAt = max(snapshot.subjects[key]!.updatedAt, at(minutes))
        if mentionsMe { snapshot.mentioned.insert(key) }
    }

    @discardableResult
    mutating func refresh(_ minutes: Double = 0) -> Board {
        memory.take(snapshot, now: at(minutes))
        return board
    }

    mutating func glows(_ minutes: Double = 0) -> Bool {
        let board = refresh(minutes)
        return !memory.announce(board).isEmpty
    }

    var board: Board { Board(snapshot, memory: memory, me: "Me") }
}

@Suite struct Sections {
    @Test func aFirstRequestWaitsForReview() {
        var world = World()
        world.request(1)
        let board = world.refresh()
        #expect(board.review.map(\.id.number) == [1])
        #expect(board.attention.isEmpty)
        #expect(board.count == 1)
    }

    @Test func aSecondRequestNeedsAttention() {
        var world = World()
        let key = world.reviewedPull(1)
        world.snapshot.requested.insert(key)
        world.snapshot.subjects[key]!.updatedAt = at(-10)
        let board1 = world.refresh()
        #expect(board1.attention.first?.reason?.text == "Re-review request")
    }

    @Test func aDraftReviewIsNotASecondRequest() {
        var world = World()
        // The reviewed search also lists a PR where you only started a review.
        let key = world.request(1)
        world.snapshot.reviewed.insert(key)
        let board = world.refresh()
        #expect(board.attention.isEmpty)
        #expect(board.review.map(\.id) == [key])
        #expect(board.review.first?.rows.first?.reason == nil)
    }

    @Test func aRequestWaitsForReviewUntilYourReviewsAreRead() {
        var world = World()
        let key = world.request(1)
        world.snapshot.reviewed.insert(key)
        world.snapshot.details[key] = nil
        let board = world.refresh()
        #expect(board.attention.isEmpty)
        #expect(board.review.map(\.id) == [key])
    }

    @Test func aDraftReviewAloneIsNotReviewed() {
        var world = World()
        let key = world.add(1)
        world.snapshot.reviewed.insert(key)
        world.comment(key, -10)
        let board = world.refresh()
        #expect(board.reviewed.isEmpty)
        #expect(board.count == 0)
    }

    @Test func aCommentOnAReviewedPullNeedsAttention() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20)
        world.comment(key, -10)
        let row = world.refresh().attention.first
        #expect(row?.reason?.text == "New comment")
        #expect(row?.url.fragment == "c-20", "opens the oldest one")
    }

    @Test func aCommentOnAPullYouHaveNotReviewedIsNoNews() {
        var world = World()
        world.comment(world.request(1), -10)
        let board = world.refresh()
        #expect(board.attention.isEmpty)
        #expect(board.count == 1)
    }

    @Test func aMentionSaysWhoAndWhere() {
        var world = World()
        world.comment(world.add(1, isPull: false), -10, by: "sam", mentionsMe: true)
        world.snapshot.mentioned.insert(world.add(2, created: -30, author: "kai", mentionsMe: true))
        let board2 = world.refresh()
        #expect(board2.attention.map { $0.reason!.text } == ["sam mentioned you in a comment", "kai mentioned you"])
    }

    @Test func aPullCountsOnceAndAMentionComesFirst() {
        var world = World()
        let key = world.request(1)
        world.comment(key, -10, by: "sam", mentionsMe: true)
        let board = world.refresh()
        #expect(board.count == 1)
        #expect(board.attention.first?.reason == .mention("sam", inComment: true))
    }

    @Test func aPushChangesNothing() {
        var world = World()
        let key = world.reviewedPull(1)
        _ = world.refresh()
        world.snapshot.subjects[key]!.updatedAt = at(5)
        let board = world.refresh(6)
        #expect(board.count == 0)
        #expect(board.reviewed.map(\.id) == [key])
    }

    @Test func botsAndYourOwnCommentsDoNotCount() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20, by: "ci[bot]", mentionsMe: true)
        world.comment(key, -10, by: "me", mentionsMe: true)
        let board3 = world.refresh()
        #expect(board3.count == 0)
    }

    @Test func yourReplyAnswersWhatCameBefore() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20, mentionsMe: true)
        world.comment(key, -10, by: "me")
        let board4 = world.refresh()
        #expect(board4.count == 0)
        world.comment(key, 3)
        let board5 = world.refresh(4)
        #expect(board5.attention.first?.reason == .comment)
    }

    @Test func reviewedKeepsYourLastState() {
        var world = World()
        let key = world.reviewedPull(1, .changesRequested, reviewed: -100)
        world.snapshot.details[key]!.myReviews.append(MyReview(.approved, at: at(-50)))
        let board6 = world.refresh()
        #expect(board6.reviewed.first?.verdict == .approved)
    }
}

@Suite struct Acknowledging {
    @Test func openingACommentSendsThePullBackToReviewed() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20)
        world.comment(key, -10)
        let row = world.refresh().attention[0]
        world.memory.open(row, in: world.snapshot)
        #expect(world.board.count == 0)
        #expect(world.board.reviewed.map(\.id) == [key])
        world.comment(key, 10)
        let board7 = world.refresh(11)
        #expect(board7.attention.first?.isNew == true)
    }

    @Test func openingAMentionGoesBackToWhereItWas() {
        var world = World()
        let asked = world.request(1)
        world.comment(asked, -10, mentionsMe: true)
        let issue = world.add(2, isPull: false)
        world.comment(issue, -10, mentionsMe: true)
        for row in world.refresh().attention { world.memory.open(row, in: world.snapshot) }
        #expect(world.board.attention.isEmpty)
        #expect(world.board.review.map(\.id) == [asked])
        #expect(world.board.row(issue) == nil)
    }

    @Test func oneClickCoversEveryComment() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20, mentionsMe: true)
        world.comment(key, -10)
        let row = world.refresh().attention[0]
        #expect(row.reason == .mention("dana", inComment: true))
        world.memory.open(row, in: world.snapshot)
        #expect(world.board.attention.isEmpty)
    }

    @Test func openingARequestOnlyRemovesTheDot() {
        var world = World()
        _ = world.refresh()
        world.request(1, updated: 1)
        let board8 = world.refresh(2)
        #expect(board8.review.first?.rows.first?.isNew == true)
        world.memory.open(world.board.review[0].rows[0], in: world.snapshot)
        let board9 = world.refresh(3)
        #expect(board9.review.first?.rows.first?.isNew == false)
    }

    @Test func aMergedPullLeavesReviewed() {
        var world = World()
        let key = world.reviewedPull(1)
        let board10 = world.refresh()
        #expect(board10.reviewed.count == 1)
        world.snapshot.reviewed.remove(key)
        world.snapshot.forgetRest()
        let board11 = world.refresh(1)
        #expect(board11.reviewed.isEmpty)
    }

    @Test func beingAskedAgainIsNewAgain() {
        var world = World()
        let key = world.request(1)
        _ = world.refresh()
        // You review it. The request search is a moment behind.
        world.snapshot.reviewed.insert(key)
        world.snapshot.details[key]!.myReviews = [MyReview(.commented, at: at(5))]
        world.snapshot.subjects[key]!.updatedAt = at(5)
        let board12 = world.refresh(5.1)
        #expect(board12.count == 0)
        world.snapshot.subjects[key]!.updatedAt = at(20)
        let row = world.refresh(20.1).attention.first
        #expect(row?.reason == .reReview)
        #expect(row?.isNew == true)
    }
}

@Suite struct News {
    @Test func theFirstLaunchHasNoDotsAndNoGlow() {
        var world = World()
        world.request(1)
        world.comment(world.reviewedPull(2), -10)
        let board = world.refresh()
        #expect(board.count == 2)
        #expect(board.waiting.allSatisfy { !$0.isNew })
        let fresh = world.memory.announce(board)
        #expect(fresh.isEmpty)
    }

    @Test func theFirstLaunchLeavesOldThreadsAlone() {
        var world = World()
        world.comment(world.reviewedPull(1, reviewed: -30 * 24 * 60), -20 * 24 * 60)
        let board13 = world.refresh()
        #expect(board13.count == 0)
    }

    @Test func eachNewThingGlowsOnce() {
        var world = World()
        _ = world.refresh()
        let key = world.reviewedPull(1)
        world.comment(key, 1)
        var glows = [world.glows(2), world.glows(3)]
        world.comment(key, 4)
        glows.append(world.glows(5))
        #expect(glows == [true, false, true])
    }

    @Test func memorySurvivesARestart() throws {
        var world = World()
        let key = world.request(1)
        _ = world.refresh()
        world.memory.acknowledge(key, upTo: at(1))
        let saved = try JSONEncoder().encode(world.memory)
        let back = try JSONDecoder().decode(Memory.self, from: saved)
        #expect(back.requests == world.memory.requests)
        #expect(back.acknowledged == world.memory.acknowledged)
        #expect(back.startedAt == world.memory.startedAt)
    }
}

@Suite struct StacksInTheList {
    /// 1 to 5 build on each other, 9 stands alone.
    private func world(asked: [Int]) -> World {
        var world = World()
        for number in asked { world.request(number) }
        world.snapshot.pulls["acme/web"] = (1...5).map { PullRef($0, base: $0 == 1 ? "main" : "b\($0 - 1)", head: "b\($0)") } + [PullRef(9, base: "main", head: "x")]
        return world
    }

    @Test func aWholeStackIsTopFirst() {
        var world = world(asked: [1, 2, 3, 4, 5, 9])
        let board = world.refresh()
        #expect(board.review.map { $0.rows.map(\.id.number) } == [[5, 4, 3, 2, 1], [9]])
        #expect(board.review[0].isWhole)
        #expect(board.review[0].stack?.base == "main")
        #expect(board.count == 6)
    }

    @Test func partOfAStackKnowsTheWholeSize() {
        var world = world(asked: [2, 4])
        let group = world.refresh().review[0]
        #expect(group.rows.map(\.id.number) == [4, 2])
        #expect(group.stack?.size == 5)
        #expect(!group.isWhole)
    }

    @Test func oneOfAStackIsANormalRow() {
        var world = world(asked: [3])
        let group = world.refresh().review[0]
        #expect(group.stack == nil)
        #expect(group.rows[0].stack?.size == 5)
    }

    @Test func circlesAndForksAreNoStacks() {
        #expect(stackPlaces([PullRef(1, base: "b", head: "a"), PullRef(2, base: "a", head: "b")]).isEmpty)
        #expect(stackPlaces([PullRef(1, base: "main", head: nil), PullRef(2, base: "fork", head: "b")]).isEmpty)
    }
}

@Suite struct Snoozing {
    @Test func aSnoozedPullWaitsOnTopOfReviewed() {
        var world = World()
        world.reviewedPull(1)
        let key = world.request(2)
        world.request(3)
        let board1 = world.refresh()
        #expect(board1.count == 2)
        world.memory.snooze(key, for: .day, now: at(1))
        let board = world.refresh(2)
        #expect(board.count == 1)
        #expect(board.review.map(\.id.number) == [3])
        #expect(board.reviewed.map(\.id.number) == [2, 1])
        #expect(board.reviewed[0].snooze?.left(at: at(2)) == "24h left")
        #expect(board.reviewed[0].verdict == nil)
    }

    @Test func theLatestSnoozeIsOnTop() {
        var world = World()
        let first = world.request(1), second = world.request(2)
        world.refresh()
        world.memory.snooze(first, for: .week, now: at(1))
        world.memory.snooze(second, for: .fourHours, now: at(2))
        let board2 = world.refresh(3)
        #expect(board2.reviewed.map(\.id) == [second, first])
    }

    @Test func nothingOnItNotifiesUntilTheTimeIsUp() {
        var world = World()
        let key = world.request(1)
        _ = world.glows()
        world.memory.snooze(key, for: .fourHours, now: at(1))
        world.comment(key, 10, mentionsMe: true)
        let glowed3 = world.glows(11)
        #expect(!glowed3)
        #expect(world.board.count == 0)
        let glowed4 = world.glows(242)
        #expect(glowed4, "it comes back with the usual glow")
        let row = world.board.attention.first
        #expect(row?.reason?.text == "dana mentioned you in a comment")
        #expect(row?.isNew == true)
    }

    @Test func itComesBackToItsOldPlaceWithADot() {
        var world = World()
        let key = world.request(1)
        // Waiting at the first launch, so it has no dot.
        let board5 = world.refresh()
        #expect(board5.waiting.first?.isNew == false)
        world.memory.snooze(key, for: .fourHours, now: at(1))
        let glowed6 = world.glows(200)
        #expect(!glowed6)
        let glowed7 = world.glows(241)
        #expect(glowed7)
        #expect(world.board.review.first?.rows.first?.isNew == true)
        let glowed8 = world.glows(242)
        #expect(!glowed8, "only once")
        world.memory.open(world.board.row(key)!, in: world.snapshot)
        #expect(world.board.row(key)?.isNew == false)
    }

    @Test func wakingItPutsItBackAsItWas() {
        var world = World()
        let key = world.request(1)
        let before = world.refresh().row(key)
        world.memory.snooze(key, for: .day, now: at(1))
        world.memory.unsnooze(key)
        let board9 = world.refresh(2)
        #expect(board9.row(key) == before)
    }

    @Test func aReviewedPullComesBackToReviewed() {
        var world = World()
        let key = world.reviewedPull(1)
        world.refresh()
        world.memory.snooze(key, for: .fourHours, now: at(1))
        let board10 = world.refresh(2)
        #expect(board10.reviewed.first?.snooze != nil)
        let glowed11 = world.glows(300)
        #expect(!glowed11)
        #expect(world.board.reviewed.first?.snooze == nil)
        #expect(world.board.reviewed.first?.verdict == .approved)
    }

    @Test func openingItDoesNotEndTheSnooze() {
        var world = World()
        let key = world.reviewedPull(1)
        world.comment(key, -20)
        world.refresh()
        world.memory.snooze(key, for: .fourHours, now: at(1))
        let row = world.refresh(2).reviewed[0]
        #expect(row.url.fragment == nil, "opens the PR itself")
        world.memory.open(row, in: world.snapshot)
        let board12 = world.refresh(241)
        #expect(board12.attention.first?.reason == .comment)
    }

    @Test func aMergedPullTakesItsSnoozeWithIt() {
        var world = World()
        let key = world.request(1)
        world.refresh()
        world.memory.snooze(key, for: .day, now: at(1))
        world.snapshot.requested.remove(key)
        let board13 = world.refresh(2)
        #expect(board13.reviewed.isEmpty)
        #expect(world.memory.snoozed.isEmpty)
    }

    @Test func itCoversOnePullOfAStack() {
        var world = World()
        let bottom = world.request(1)
        world.request(2)
        world.snapshot.pulls["acme/web"] = [PullRef(1, base: "main", head: "a"), PullRef(2, base: "a", head: "b")]
        let board14 = world.refresh()
        #expect(board14.review.first?.isWhole == true)
        world.memory.snooze(bottom, for: .day, now: at(1))
        let board = world.refresh(2)
        #expect(board.review.first?.stack == nil)
        #expect(board.review.first?.rows.map(\.id.number) == [2])
    }

    @Test func theTimeLeftIsRoundedUp() {
        let week = Snooze(since: start, until: start.addingTimeInterval(Nap.week.seconds))
        func left(_ hours: Double) -> String { week.left(at: week.until.addingTimeInterval(-hours * 3600)) }
        #expect(left(168) == "7d left")
        #expect(left(47) == "2d left")
        #expect(left(24) == "24h left")
        #expect(left(22.5) == "23h left")
        #expect(left(0.99) == "1h left")
        #expect(left(0.5) == "30m left")
        #expect(left(-1) == "1m left")
        #expect(Nap.allCases.map(\.short) == ["4h", "8h", "24h", "2d", "3d", "1w"])
        #expect(Nap.allCases.map(\.name) == ["4 hours", "8 hours", "24 hours", "2 days", "3 days", "1 week"])
    }
}

@Suite struct Clearing {
    @Test func whatOpeningWouldChangeCanBeCleared() {
        var world = World()
        let old = world.request(1), talk = world.reviewedPull(2)
        world.comment(talk, -20)
        world.refresh()
        let fresh = world.request(3)
        let board = world.refresh(1)
        #expect(board.row(old)?.isClearable == false)
        #expect(board.row(fresh)?.isClearable == true)
        #expect(board.row(talk)?.isNew == false)
        #expect(board.row(talk)?.isClearable == true, "no dot since the first launch, but it can still leave")
        world.memory.open(board.row(talk)!, in: world.snapshot)
        #expect(world.board.reviewed.map(\.id) == [talk])
        #expect(world.board.reviewed[0].isClearable == false)
    }
}

@Suite struct Undoing {
    /// Runs an action on rows, and returns the way back.
    private func undo(_ world: inout World, _ keys: [Key], _ action: (inout Memory, Snapshot) -> Void) -> Undo {
        let before = world.memory
        action(&world.memory, world.snapshot)
        return Undo("Done", of: keys, from: before, to: world.memory)
    }

    @Test func aSnoozedPullComesBackAsItWas() {
        var world = World()
        let key = world.request(1)
        let before = world.refresh().row(key)
        let undo = undo(&world, [key]) { memory, _ in memory.snooze(key, for: .day, now: at(1)) }
        #expect(world.board.count == 0)
        undo.putBack(in: &world.memory)
        #expect(world.refresh(2).row(key) == before)
    }

    @Test func clearedNewsComesBackWithItsDot() {
        var world = World()
        world.refresh()
        let commented = world.reviewedPull(1), asked = world.request(2, updated: 1)
        world.comment(commented, 2)
        let before = world.refresh(3), rows = [commented, asked].map { before.row($0)! }
        #expect(rows.map(\.isNew) == [true, true])
        let undo = undo(&world, rows.map(\.id)) { memory, snapshot in for row in rows { memory.open(row, in: snapshot) } }
        #expect(world.board.attention.isEmpty)
        undo.putBack(in: &world.memory)
        #expect(world.board.row(commented) == rows[0])
        #expect(world.board.row(asked) == rows[1])
    }

    @Test func theNewsOnYourOwnPullComesBack() {
        var world = World()
        world.refresh()
        let key = world.add(1)
        world.snapshot.mine.insert(key)
        world.snapshot.states[key] = PullState(head: "a", merge: .conflicts)
        let row = world.refresh(1).news[0]
        let undo = undo(&world, [key]) { $0.open(row, in: $1) }
        #expect(world.refresh(2).news.isEmpty)
        undo.putBack(in: &world.memory)
        #expect(world.refresh(3).news == [row])
    }

    /// The list can refresh between the action and ⌘Z.
    @Test func whatCameMeanwhileStays() {
        var world = World()
        world.refresh()
        let cleared = world.reviewedPull(1), other = world.reviewedPull(2)
        world.comment(cleared, 2)
        let row = world.refresh(3).row(cleared)!
        let undo = undo(&world, [cleared]) { $0.open(row, in: $1) }
        world.comment(cleared, 4)
        world.comment(other, 4)
        world.refresh(5)
        undo.putBack(in: &world.memory)
        let board = world.refresh(6)
        #expect(Set(board.attention.map(\.id)) == [cleared, other])
        #expect(board.row(cleared)?.url == row.url, "opens the oldest comment again")
    }

    /// It was snoozed, the time ran out or you woke it: there is nothing left to undo.
    @Test func whatChangedSinceIsLeftAlone() {
        var world = World()
        let key = world.request(1)
        world.refresh()
        let undo = undo(&world, [key]) { memory, _ in memory.snooze(key, for: .fourHours, now: at(1)) }
        world.refresh(242)
        undo.putBack(in: &world.memory)
        #expect(world.board.row(key)?.isNew == true)
    }

    @Test func aPullThatLeftDoesNotComeBack() {
        var world = World()
        let key = world.request(1)
        world.refresh()
        let undo = undo(&world, [key]) { memory, _ in memory.snooze(key, for: .day, now: at(1)) }
        world.snapshot.requested.remove(key)
        world.refresh(2)
        undo.putBack(in: &world.memory)
        #expect(world.refresh(3).rows.isEmpty)
        #expect(world.memory.requests.isEmpty)
    }

    @Test func theFooterSaysWhatHappened() {
        #expect(Nap.day.done(1) == "Snoozed for 24 hours")
        #expect(Nap.twoDays.done(3) == "3 PRs snoozed for 2d")
        #expect(clearedText(1, ofSelection: false) == "News cleared")
        #expect(clearedText(1, ofSelection: true) == "News on 1 PR cleared")
        #expect(clearedText(2, ofSelection: true) == "News on 2 PRs cleared")
    }
}

@Suite struct Ages {
    private func age(_ seconds: Double) -> Age { Age(of: start, now: start.addingTimeInterval(seconds)) }

    @Test func theHeaderIsShort() {
        #expect([2, 12, 250, 7300].map { age($0).short } == ["just now", "12s\u{a0}ago", "4m\u{a0}ago", "2h\u{a0}ago"])
        #expect(age(-3).short == "just now", "the clock of the Mac was set back")
    }

    @Test func aSentenceDoesNotCountSeconds() {
        #expect([12, 250, 7300].map { age($0).long } == ["less than a minute ago", "4 min ago", "2 h ago"])
    }
}
