import Foundation
import Testing
@testable import LiteCore

@Suite struct RowActions {
    private func row(_ reason: Reason? = nil, isNew: Bool = false, stack: Int? = nil, snooze: Snooze? = nil) -> Row {
        let key = Key("acme/web", 7), url = URL(string: "https://github.com/acme/web/pull/7")!
        return Row(
            subject: Subject(key: key, title: "Title", author: Person("dana"), url: url, createdAt: .distantPast, updatedAt: .distantPast),
            reason: reason, url: url, isNew: isNew, at: .distantPast, stack: StackPlace(id: 7, position: 1, size: 2, base: "main", number: stack), snooze: snooze, signature: "")
    }

    @Test func aReviewCanBeSnoozedAndYourOwnPRCannot() {
        #expect(row().actions(on: .reviews, canResume: false) == [.open, .chat, .snooze, .clear, .copyLink])
        #expect(row().actions(on: .mine, canResume: false) == [.open, .chat, .clear, .copyLink])
    }

    @Test func aSnoozedRowWakesAndAKnownChatGoesOn() {
        let row = row(snooze: Snooze(since: .distantPast, until: .distantFuture))
        #expect(row.actions(on: .reviews, canResume: true) == [.open, .resume, .wake, .clear, .copyLink])
    }

    /// PRs that only build on each other's branches have no stack to open.
    @Test func onlyAStackWithANumberOpens() {
        #expect(row(stack: 12).actions(on: .reviews, canResume: false).last == .openStack(12))
        #expect(row(stack: 12).actions(on: .mine, canResume: false).last == .openStack(12))
        #expect(row(stack: 12).word(for: .openStack(12), nap: .day) == "Open stack #12")
    }

    @Test func clearIsDimmedWithoutNews() {
        #expect(!row().allows(.clear))
        #expect(row(isNew: true).allows(.clear))
        #expect(row(.comment).allows(.clear))
        #expect(row().allows(.open))
    }

    @Test func theMenuSaysWhatOpens() {
        #expect(row().word(for: .open, nap: .day) == "Open on GitHub")
        #expect(row(.reReview).word(for: .open, nap: .day) == "Open on GitHub")
        #expect(row(.comment).word(for: .open, nap: .day) == "Open the comment")
        #expect(row(.commentFrom("Priya", several: true)).word(for: .open, nap: .day) == "Open the comment")
        #expect(row(.mention("Dana", inComment: true)).word(for: .open, nap: .day) == "Open the mention")
        #expect(row().word(for: .snooze, nap: .twoDays) == "Snooze 2 days")
        #expect(row().word(for: .clear, nap: .day) == "Clear news")
    }
}
