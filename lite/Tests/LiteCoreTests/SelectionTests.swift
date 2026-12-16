import Foundation
import Testing
@testable import LiteCore

@Suite struct Selecting {
    private let web = (1...5).map { Key("acme/web", $0) }
    private let api = Key("acme/api", 9)

    @Test func shiftDownSelectsFromTheCursorAndStopsAtTheEdge() {
        var selection = Selection()
        let r1 = selection.extend(from: web[2], by: 1, in: web)
        #expect(r1 == web[3])
        #expect(selection.keys == [web[2], web[3]])
        let r2 = selection.extend(from: web[3], by: 1, in: web)
        #expect(r2 == web[4])
        // The last row of the repository: the cursor stays.
        let r3 = selection.extend(from: web[4], by: 1, in: web)
        #expect(r3 == web[4])
        #expect(Set(selection.keys) == Set(web[2...4]))
    }

    /// As in a list of macOS: going back makes the range smaller, and past where it started it grows on the other side.
    @Test func goingBackShrinksTheRange() {
        var selection = Selection()
        _ = selection.extend(from: web[1], by: 1, in: web)
        _ = selection.extend(from: web[2], by: 1, in: web)
        let r4 = selection.extend(from: web[3], by: -1, in: web)
        #expect(r4 == web[2])
        #expect(selection.keys == [web[1], web[2]])
        _ = selection.extend(from: web[2], by: -1, in: web)
        #expect(selection.keys == [web[1]])
        _ = selection.extend(from: web[1], by: -1, in: web)
        #expect(Set(selection.keys) == [web[0], web[1]])
    }

    @Test func aRefusedRowSaysWhatToDoFirst() {
        var selection = Selection()
        #expect(selection.refusal == nil)
        _ = selection.add(web[0])
        let added = selection.add(api)
        #expect(!added)
        #expect(selection.refusal == "Unselect acme/web first")
    }

    @Test func aRangeKeepsWhatWasSelectedBefore() {
        var selection = Selection()
        let r5 = selection.add(web[0])
        #expect(r5)
        _ = selection.extend(from: web[3], by: -1, in: web)
        _ = selection.extend(from: web[2], by: 1, in: web)
        // Back to where it started: only the cursor and what was there before.
        #expect(Set(selection.keys) == [web[0], web[3]])
    }

    /// The cursor moved without ⇧, with the keys or the mouse: the next range starts where it is.
    @Test func aRangeStartsAgainWhereTheCursorIs() {
        var selection = Selection()
        _ = selection.extend(from: web[0], by: 1, in: web)
        _ = selection.extend(from: web[3], by: 1, in: web)
        #expect(Set(selection.keys) == [web[0], web[1], web[3], web[4]])
    }

    @Test func shiftClickSelectsUpToTheRow() {
        var selection = Selection()
        let r6 = selection.extend(from: web[1], to: web[3], in: web)
        #expect(r6)
        #expect(Set(selection.keys) == Set(web[1...3]))
        // From the same start again.
        let r7 = selection.extend(from: web[3], to: web[0], in: web)
        #expect(r7)
        #expect(Set(selection.keys) == Set(web[0...1]))
    }

    @Test func oneRepositoryAtATime() {
        var selection = Selection()
        let r8 = selection.add(web[0])
        #expect(r8)
        let r9 = selection.add(api)
        #expect(!r9)
        #expect(!selection.allows(api))
        let r10 = selection.extend(from: api, by: 1, in: [api])
        #expect(r10 == nil)
        let r11 = selection.extend(from: api, to: api, in: [api])
        #expect(!r11)
        #expect(selection.keys == [web[0]])
        #expect(selection.repository == "acme/web")
        selection.remove(web[0])
        let r12 = selection.add(api)
        #expect(r12)
    }

    @Test func addAndRemoveOneRow() {
        var selection = Selection()
        let r13 = selection.add(web[2])
        #expect(r13)
        let r14 = selection.add(web[2])
        #expect(r14)
        #expect(selection.keys == [web[2]])
        let r15 = selection.toggle(web[3])
        #expect(r15)
        #expect(selection.contains(web[3]))
        let r16 = selection.toggle(web[3])
        #expect(r16)
        #expect(!selection.contains(web[3]))
        selection.remove(web[2])
        #expect(selection.isEmpty)
        #expect(selection.repository == nil)
    }

    /// A refresh took some away, or a repository was folded.
    @Test func whatLeftTheListIsUnselected() {
        var selection = Selection()
        _ = selection.extend(from: web[0], to: web[2], in: web)
        selection.keep([web[0], web[2], api])
        #expect(selection.keys == [web[0], web[2]])
        selection.keep([])
        #expect(selection.isEmpty)
    }

    /// The menu and the keys act on all selected rows when the row is one of several. Otherwise on that row alone.
    @Test func whatAKeyActsOn() {
        var selection = Selection()
        #expect(selection.rows(for: web[0]) == [web[0]])
        _ = selection.add(web[1])
        #expect(selection.rows(for: web[1]) == [web[1]])
        _ = selection.add(web[2])
        #expect(selection.rows(for: web[2]) == [web[1], web[2]])
        #expect(selection.rows(for: web[0]) == [web[0]])
        // ⌘C and ⌘↵ are about the selection wherever the cursor is.
        #expect(selection.rows(for: web[0], always: true) == [web[1], web[2]])
        #expect(Selection().rows(for: web[0], always: true) == [web[0]])
    }

    @Test func escUnselectsBeforeItCloses() {
        var selection = Selection()
        #expect(selection.escape(inSettings: false) == .close)
        #expect(selection.escape(inSettings: true) == .back)
        _ = selection.add(web[0])
        #expect(selection.escape(inSettings: false) == .unselect)
        #expect(selection.escape(inSettings: true) == .back)
    }
}

@Suite struct SelectionBlocks {
    private func row(_ repo: String, _ number: Int, stack: StackPlace? = nil) -> Row {
        let url = URL(string: "https://github.com/\(repo)/pull/\(number)")!
        return Row(
            subject: Subject(key: Key(repo, number), title: "Title", author: Person("octocat"), url: url, createdAt: .distantPast, updatedAt: .distantPast),
            url: url, isNew: false, at: .distantPast, stack: stack, signature: "")
    }

    @Test func aRepositoryIsOneBlockUnlessFolded() {
        let web = Repository(id: "acme/web", news: [row("acme/web", 1)], groups: [Group(rows: [row("acme/web", 2), row("acme/web", 3)])])
        let api = Repository(id: "acme/api", news: [row("acme/api", 4)])
        let blocks = selectionBlocks([api, web], folded: ["acme/api"], reviewed: [])
        #expect(blocks == [[1, 2, 3].map { Key("acme/web", $0) }])
    }

    /// Reviewed is not sorted by repository: rows next to each other in one repository go together.
    @Test func reviewedRowsGoTogetherByRepository() {
        let reviewed = [row("acme/web", 5), row("acme/web", 6), row("acme/api", 7), row("acme/web", 8)]
        #expect(selectionBlocks([], folded: [], reviewed: reviewed) == [[Key("acme/web", 5), Key("acme/web", 6)], [Key("acme/api", 7)], [Key("acme/web", 8)]])
    }
}

@Suite struct SeveralRows {
    private func row(_ number: Int, isNew: Bool = false, stack: Int? = nil, snoozed: Bool = false) -> Row {
        let key = Key("acme/web", number), url = URL(string: "https://github.com/acme/web/pull/\(number)")!
        return Row(
            subject: Subject(key: key, title: "Title", author: Person("octocat"), url: url, createdAt: .distantPast, updatedAt: .distantPast),
            url: url, isNew: isNew, at: .distantPast, stack: stack.map { StackPlace(id: $0, position: 1, size: 3, base: "main", number: $0) },
            snooze: snoozed ? Snooze(since: .distantPast, until: .distantFuture) : nil, signature: "")
    }

    private func selection(_ rows: [Row]) -> Selection {
        var selection = Selection()
        for row in rows { _ = selection.add(row.id) }
        return selection
    }

    @Test func aRowAloneOffersSelect() {
        let one = row(1), other = row(2)
        #expect(Selection().actions(for: one, among: [one], on: .mine, canResume: false) == [.open, .chat, .clear, .copyLink, .select])
        let selected = selection([one])
        #expect(selected.actions(for: one, among: [one], on: .mine, canResume: false).last == .unselect)
        #expect(selected.actions(for: other, among: [one, other], on: .mine, canResume: false).last == .select)
    }

    @Test func aRowOfAnotherRepositoryCannotBeSelected() {
        let one = row(1)
        var selection = Selection()
        _ = selection.add(Key("acme/api", 3))
        #expect(!selection.allows(.select, for: one, among: [one]))
    }

    @Test func severalRowsActTogether() {
        let rows = [row(1, isNew: true), row(2), row(3)]
        let selection = selection(rows)
        #expect(selection.actions(for: rows[1], among: rows, on: .reviews, canResume: true) == [.open, .chat, .snooze, .clear, .copyLink, .unselect, .unselectAll])
        #expect(selection.word(for: .open, among: rows, nap: .day) == "Open 3 PRs")
        #expect(selection.word(for: .chat, among: rows, nap: .day) == "Chat about 3 PRs")
        #expect(selection.word(for: .snooze, among: rows, nap: .day) == "Snooze 3 PRs, 24 hours")
        #expect(selection.word(for: .copyLink, among: rows, nap: .day) == "Copy 3 links")
        #expect(selection.word(for: .unselectAll, among: rows, nap: .day) == "Unselect all")
    }

    /// Clear counts only the rows with news, and is dimmed without any.
    @Test func clearCountsTheRowsWithNews() {
        let rows = [row(1, isNew: true), row(2), row(3, isNew: true)]
        #expect(selection(rows).word(for: .clear, among: rows, nap: .day) == "Clear news on 2 PRs")
        #expect(selection(rows).allows(.clear, for: rows[0], among: rows))
        let calm = [row(1), row(2)]
        #expect(selection(calm).word(for: .clear, among: calm, nap: .day) == "Clear news")
        #expect(!selection(calm).allows(.clear, for: calm[0], among: calm))
        let one = [row(1, isNew: true), row(2)]
        #expect(selection(one).word(for: .clear, among: one, nap: .day) == "Clear news on 1 PR")
    }

    @Test func allSnoozedWake() {
        let rows = [row(1, snoozed: true), row(2, snoozed: true)]
        #expect(selection(rows).actions(for: rows[0], among: rows, on: .reviews, canResume: false).contains(.wake))
        #expect(selection(rows).word(for: .wake, among: rows, nap: .day) == "Wake 2 PRs")
        let some = [row(1, snoozed: true), row(2)]
        #expect(selection(some).actions(for: some[0], among: some, on: .reviews, canResume: false).contains(.snooze))
    }

    /// A chat about several PRs is always a new one.
    @Test func severalNeverResume() {
        let rows = [row(1), row(2)]
        #expect(selection(rows).actions(for: rows[0], among: rows, on: .mine, canResume: true).contains(.chat))
    }

    @Test func openStackOnlyWhenAllAreInOne() {
        let same = [row(1, stack: 12), row(2, stack: 12)]
        #expect(selection(same).actions(for: same[0], among: same, on: .mine, canResume: false).contains(.openStack(12)))
        let mixed = [row(1, stack: 12), row(2, stack: 13)]
        #expect(!selection(mixed).actions(for: mixed[0], among: mixed, on: .mine, canResume: false).contains { if case .openStack = $0 { true } else { false } })
        let some = [row(1, stack: 12), row(2)]
        #expect(!selection(some).actions(for: some[0], among: some, on: .mine, canResume: false).contains(.openStack(12)))
    }

    @Test func theChatGetsAllLinks() {
        let urls = [1, 2].map { URL(string: "https://github.com/acme/web/pull/\($0)")! }
        #expect(chatPrompt(urls) == "Context only. Reply \"OK\" and wait for my instructions.\n\nhttps://github.com/acme/web/pull/1\nhttps://github.com/acme/web/pull/2")
        #expect(chatTitle(count: 2, repo: "acme/web") == "2 PRs in acme/web")
    }

    @Test func aChatOfSeveralNamesItsWindow() {
        let script = chatScript(["claude"], in: "/tmp", shell: "/bin/zsh", note: "/tmp/note", title: "2 PRs in acme/web")
        #expect(script.contains("printf '\\033]0;%s\\007' '2 PRs in acme/web'\n"))
        #expect(!chatScript(["claude"], in: "/tmp", shell: "/bin/zsh", note: "/tmp/note").contains("]0;"))
    }
}
