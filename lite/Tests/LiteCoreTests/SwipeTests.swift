import Testing

@testable import LiteCore

@Suite struct Swipes {
    private let both = Swipe(width: 400, left: 84, right: 112)

    @Test func aShortSwipeSpringsBack() {
        #expect(both.end(at: 0) == .close)
        #expect(both.end(at: 36) == .close)
        #expect(both.end(at: -36) == .close)
    }

    @Test func aLongerOneLeavesTheButtonOpen() {
        #expect(both.end(at: 37) == .open(.left))
        #expect(both.end(at: -200) == .open(.right))
        #expect(both.rest(.left) == 90)
        #expect(both.rest(.right) == -118)
    }

    @Test func pastHalfTheRowItActs() {
        #expect(both.end(at: 201) == .act(.left))
        #expect(both.end(at: -201) == .act(.right))
        #expect(!both.acts(at: 200))
    }

    @Test func theRowStopsBeforeItsEnd() {
        #expect(both.offset(for: 150) == 150)
        #expect(both.offset(for: 900) == 392)
        #expect(both.offset(for: -900) == -392)
    }

    @Test func withoutAButtonItOnlyGivesALittle() {
        let one = Swipe(width: 400, left: 84, right: nil)
        #expect(one.offset(for: -100) == -18)
        #expect(one.end(at: -300) == .close)
        #expect(one.end(at: 300) == .act(.left))
    }
}
