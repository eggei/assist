import Foundation
import Testing

@testable import LiteCore

private let now = Date(timeIntervalSince1970: 1_800_000_000)
private let api = "acme/api", web = "acme/web"

/// A PR that waits for your review, or one of yours.
private func row(_ repo: String, _ number: Int, stack: StackPlace? = nil, isNew: Bool = false) -> Row {
    let subject = Subject(key: Key(repo, number), title: "PR \(number)", author: Person("dana"), url: URL(string: "https://github.com/\(repo)/pull/\(number)")!, createdAt: now, updatedAt: now)
    return Row(subject: subject, url: subject.url, isNew: isNew, at: now, stack: stack, signature: "")
}

private func place(_ position: Int, number: Int? = 12) -> StackPlace { StackPlace(id: 1, position: position, size: 2, base: "main", number: number) }

@Suite struct Repositories {
    private var board: Board {
        var board = Board()
        board.attention = [row(web, 9, isNew: true), row(api, 8)]
        board.review = grouped([row(web, 1, stack: place(1)), row(web, 2, stack: place(2)), row(web, 5), row("Beta/app", 3, isNew: true)])
        board.reviewed = [row("acme/old", 7)]
        board.news = [row(web, 20, isNew: true)]
        board.mine = grouped([row(api, 21), row(web, 22)])
        return board
    }

    @Test func eachTabIsSortedByNameWithNewsOnTop() {
        let reviews = board.repositories(.reviews)
        #expect(reviews.map(\.id) == [api, web, "Beta/app"])
        #expect(reviews[1].rows.map(\.id.number) == [9, 2, 1, 5])
        #expect(reviews.flatMap(\.rows).count == board.waiting.count)
        #expect(board.repositories(.mine).map { $0.rows.map(\.id.number) } == [[21], [20, 22]])
        #expect(Board().repositories(.reviews).isEmpty)
    }

    @Test func aHeadingKnowsWhatIsNewBelowIt() {
        #expect(board.repositories(.reviews).map(\.fresh) == [0, 1, 1])
    }

    @Test func foldedRowsAreNoStops() {
        let stops = board.repositories(.reviews).stops(folded: [web, "acme/gone"])
        #expect(stops == [.repository(api), .row(Key(api, 8)), .repository(web), .repository("Beta/app"), .row(Key("Beta/app", 3))])
    }

    @Test func spaceFoldsAHeadingAndElsewhereReviewed() {
        #expect(spaceKey(at: .repository(web), hasReviewed: true) == .fold(web))
        #expect(spaceKey(at: .repository(web), hasReviewed: false) == .fold(web))
        #expect(spaceKey(at: .row(Key(web, 1)), hasReviewed: true) == .reviewed)
        #expect(spaceKey(at: nil, hasReviewed: true) == .reviewed)
        #expect(spaceKey(at: .row(Key(web, 1)), hasReviewed: false) == nil)
    }

    @Test func theListStartsOnARow() {
        let all = board.repositories(.reviews)
        #expect(all.stops(folded: [api]).start == .row(Key(web, 9)))
        #expect(all.stops(folded: [api, web, "Beta/app"]).start == .repository(api))
        #expect([Stop]().start == nil)
    }

    @Test func theSelectionGoesToTheNextRowWhenItsRowLeaves() {
        let old: [Stop] = [.repository(api), .row(Key(api, 1)), .row(Key(api, 2)), .repository(web), .row(Key(web, 3))]
        func follower(of gone: Int, left: [Int]) -> Stop? { left.map { old[$0] }.follower(of: old[gone], in: old) }
        #expect(follower(of: 1, left: [0, 2, 3, 4]) == old[2])
        // Over the heading of the next repository.
        #expect(follower(of: 2, left: [0, 1, 3, 4]) == old[4])
        #expect(follower(of: 4, left: [0, 1, 2]) == old[2])
        #expect(follower(of: 1, left: [3]) == old[3])
        #expect(follower(of: 1, left: []) == nil)
        #expect(old.follower(of: nil, in: []) == old[1])
    }

    @Test func aStackKnowsItsNumberOnGitHub() {
        let places = stackPlaces([PullRef(1, base: "main", head: "a", stack: 12), PullRef(2, base: "a", head: "b", stack: 12), PullRef(3, base: "main", head: "c"), PullRef(4, base: "c", head: "d")])
        #expect(places[2]?.number == 12)
        #expect(places[4] != nil && places[4]?.number == nil)
        #expect(grouped([row(web, 1, stack: place(1, number: nil)), row(web, 2, stack: place(2))]).first?.number == 12)
        #expect(Key(web, 2).stackURL(12)?.absoluteString == "https://github.com/acme/web/stack/12")
    }

    @Test func theTabAndTheFoldsAreSaved() throws {
        var memory = Memory()
        memory.tab = .mine
        memory.folded = [.reviews: [web], .mine: [api, web]]
        let saved = try JSONEncoder().encode(memory)
        let loaded = try JSONDecoder().decode(Memory.self, from: saved)
        #expect(loaded.tab == .mine)
        #expect(loaded.folded == memory.folded)

        // A list saved before there were folds.
        var old = try #require(try JSONSerialization.jsonObject(with: saved) as? [String: Any])
        old["tab"] = nil
        old["folded"] = nil
        let older = try JSONDecoder().decode(Memory.self, from: JSONSerialization.data(withJSONObject: old))
        #expect(older.tab == .reviews)
        #expect(older.folded.isEmpty)
    }
}
