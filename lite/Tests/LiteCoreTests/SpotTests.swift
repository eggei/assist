import Foundation
import Testing

@testable import LiteCore

/// The laptop, 1800 by 1130 under its menu bar, with a lower screen on its right.
private let laptop = CGRect(x: 0, y: 0, width: 1800, height: 1130), right = CGRect(x: 1800, y: 200, width: 1600, height: 875)

private func spot(_ x: CGFloat, _ y: CGFloat, on screens: [CGRect] = [laptop]) -> Spot { Spot(CGPoint(x: x, y: y), width: 460, on: screens) }

@Suite struct Spots {
    @Test func inTheMiddleItStaysWhereYouPutIt() {
        #expect(spot(600, 800).corner == CGPoint(x: 600, y: 800))
        #expect(spot(600, 800).height == 792)
    }

    @Test func furtherDownItIsShorterAndUpAgainTaller() {
        #expect([900, 600, 300, 900].map { spot(600, $0).height } == [892, 592, 292, 892])
    }

    @Test func itStopsWhileARowStillFits() {
        for y in [228.0, 100, -500] {
            #expect(spot(600, y).corner.y == 228)
            #expect(spot(600, y).height == Spot.least)
        }
    }

    @Test func theHeaderStaysBelowTheMenuBar() { #expect(spot(600, 1169).corner.y == 1130) }

    @Test func itGoesOverTheSidesButNotAway() {
        #expect(spot(-200, 800).corner.x == -200)
        #expect(spot(1500, 800).corner.x == 1500)
        #expect(spot(-900, 800).corner.x == -340)
        #expect(spot(2500, 800).corner.x == 1680)
        // Whatever the side, it is as tall as before.
        #expect(spot(-900, 800).height == 792)
    }

    @Test func theScreenWithMoreOfTheHeaderCounts() {
        let both = [laptop, right]
        #expect(spot(1560, 800, on: both) == spot(1560, 800))
        #expect(spot(1600, 800, on: both).corner == CGPoint(x: 1600, y: 800))
        #expect(spot(1600, 800, on: both).height == 592)
        // Too high for the right one.
        #expect(spot(2400, 1130, on: both).corner == CGPoint(x: 2400, y: 1075))
    }

    @Test func aPlaceOnAScreenThatIsGoneFallsBack() {
        let old = spot(2400, 900, on: [laptop, right]).corner
        #expect(Spot(old, width: 460, on: [laptop]).corner == CGPoint(x: 1680, y: 900))
        #expect(Spot(old, width: 460, on: []).corner == old)
    }

    @Test func aSmallScreenKeepsTheTop() {
        let tiny = spot(0, 50, on: [CGRect(x: 0, y: 0, width: 600, height: 200)])
        #expect(tiny.corner.y == 200)
        #expect(tiny.height == Spot.least)
    }

    @Test func aPlaceItChoseIsAlreadyRight() {
        for screens in [[laptop], [laptop, right], [right]] {
            for x in stride(from: -1000.0, to: 4000, by: 170) {
                for y in stride(from: -400.0, to: 1600, by: 90) {
                    let first = spot(x, y, on: screens)
                    #expect(Spot(first.corner, width: 460, on: screens) == first)
                }
            }
        }
    }

    @Test func aSavedListKeepsItsPlace() throws {
        var memory = Memory()
        #expect(memory.pinnedAt == nil)
        memory.pinnedAt = CGPoint(x: -120, y: 640)
        let data = try JSONEncoder().encode(memory)
        #expect(try JSONDecoder().decode(Memory.self, from: data).pinnedAt == memory.pinnedAt)
        // Saved before you could pin it.
        var old = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
        old["pinnedAt"] = nil
        #expect(try JSONDecoder().decode(Memory.self, from: JSONSerialization.data(withJSONObject: old)).pinnedAt == nil)
    }
}
