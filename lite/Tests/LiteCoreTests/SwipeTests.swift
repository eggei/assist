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

@Suite struct TwoFingers {
    private let here = (x: 200.0, y: 100.0), there = (x: 200.0, y: 300.0)

    @Test func sidewaysIsASwipe() {
        var fingers = Fingers()
        #expect(fingers.feel(.began, at: here) == .list)
        #expect(fingers.feel(.moved, x: 1, at: here) == .list)
        #expect(fingers.feel(.moved, x: 3, y: 1, at: here) == .start(4))
        #expect(fingers.feel(.moved, x: 5, y: 9, at: here) == .move(5))
        #expect(fingers.feel(.ended, at: here) == .letGo)
        #expect(fingers.feel(.glides, x: 5, at: here) == .glide)
    }

    @Test func upAndDownNeverBecomesOne() {
        var fingers = Fingers()
        _ = fingers.feel(.began, at: here)
        #expect(fingers.feel(.moved, x: 1, y: 4, at: here) == .list)
        #expect(fingers.feel(.moved, x: 50, at: here) == .list)
        #expect(fingers.feel(.ended, at: here) == .list)
        #expect(fingers.feel(.glides, x: 9, at: here) == .list)
    }

    /// The row of the last swipe moved instead of the one under the pointer.
    @Test func aSwipeWithoutABeginningIsANewOne() {
        var fingers = Fingers()
        _ = fingers.feel(.began, at: here)
        #expect(fingers.feel(.moved, x: 10, at: here) == .start(10))
        #expect(fingers.feel(.ended, at: here) == .letGo)
        #expect(fingers.feel(.moved, x: 10, at: here) == .start(10), "after the end")
        #expect(fingers.feel(.moved, x: 10, at: there) == .start(10), "without an end, somewhere else")
        _ = fingers.feel(.glides, x: 1, at: there)
        #expect(fingers.feel(.moved, x: -10, at: there) == .start(-10), "after the glide")
    }
}
