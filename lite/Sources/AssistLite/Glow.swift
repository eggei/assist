import SwiftUI

/// Soft light that rises from the edge of the notch in a few long, low waves. Each one drifts,
/// swells and changes strength at its own pace, and it never repeats.
struct Glow: View {
    /// The black shape the light comes from. Its top edge is the edge of the screen.
    var shape: CGSize
    var moving: Bool

    /// Room around the shape for the light.
    static let margin: CGFloat = 48
    private static let shades = [Color(hex: 0xd24e12), Color(hex: 0xee7a36), Color(hex: 0xffb067)]
    /// A wave is three shapes of falling height, so it fades out toward its tip.
    private static let layers: [(reach: Double, blur: Double, strength: Double)] = [(1, 3.4, 0.26), (0.66, 2.2, 0.34), (0.34, 1.1, 0.5)]

    var body: some View {
        // 30 frames a second: the light is slow, so more would only cost power.
        TimelineView(.animation(minimumInterval: 1 / 30, paused: !moving)) { time in
            Canvas { context, _ in
                draw(in: &context, at: moving ? time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1_000_000) : 5)
            }
        }
        .frame(width: shape.width + 2 * Glow.margin, height: shape.height + Glow.margin)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func draw(in context: inout GraphicsContext, at t: Double) {
        context.translateBy(x: Glow.margin, y: 0)
        let edge = Edge(shape)
        // A faint line that is always there, so the edge never goes dark between waves.
        context.drawLayer { layer in
            layer.addFilter(.blur(radius: 1))
            layer.stroke(edge.outline, with: .color(Glow.shades[1].opacity(0.3)), lineWidth: 2.4)
        }
        let waves = (0..<Wave.count).map { Wave($0, along: edge.length, at: t) }
        for (reach, blur, strength) in Glow.layers {
            context.drawLayer { layer in
                layer.addFilter(.blur(radius: blur))
                for (i, wave) in waves.enumerated() {
                    layer.fill(edge.path(of: wave, reach: reach), with: .color(Glow.shades[i % 3].opacity(strength * wave.light)))
                }
            }
        }
    }
}

/// One wave at one moment.
struct Wave {
    static let count = 6
    var at: Double
    var long: Double
    var high: Double
    var light: Double

    init(_ i: Int, along length: Double, at t: Double) {
        let turn = Double(i) * 1.7 + 1
        let size = 0.5 + 0.5 * Wave.drift(t * 1.2, turn + 11), strong = 0.5 + 0.5 * Wave.drift(t * 1.5, turn + 23)
        at = length * ((Double(i) + 0.5) / Double(Wave.count) + 0.22 * Wave.drift(t, turn))
        long = 21 + 8 * Wave.drift(t * 0.8, turn + 5)
        high = 4 + 15 * size
        light = 0.12 + 0.88 * strong * strong * (3 - 2 * strong)
    }

    /// Slow, uneven change between -1 and 1. Every seed gives a different course.
    private static func drift(_ t: Double, _ seed: Double) -> Double {
        0.5 * sin(0.37 * t + seed * 2.4) + 0.3 * sin(0.61 * t + seed * 5.1 + 1.3 * sin(0.19 * t + seed)) + 0.2 * sin(1.03 * t + seed * 3.7)
    }
}

/// The left side, the bottom and the right side of the notch, as points with the way out.
private struct Edge {
    struct Spot { var along: Double, at: CGPoint, out: CGVector }
    let length: Double
    let outline: Path
    private let spots: [Spot]

    init(_ size: CGSize, radius r: Double = 10) {
        let w = size.width, h = size.height, side = h - r, corner = Double.pi * r / 2, bottom = w - 2 * r
        let all = 2 * side + 2 * corner + bottom, n = Int((all / 2.5).rounded())
        length = all
        let spots = (0...n).map { i in
            let along = all * Double(i) / Double(n)
            var s = along
            if s <= side { return Spot(along: along, at: CGPoint(x: 0, y: s), out: CGVector(dx: -1, dy: 0)) }
            s -= side
            if s <= corner {
                let k = s / r
                return Spot(along: along, at: CGPoint(x: r - r * cos(k), y: side + r * sin(k)), out: CGVector(dx: -cos(k), dy: sin(k)))
            }
            s -= corner
            if s <= bottom { return Spot(along: along, at: CGPoint(x: r + s, y: h), out: CGVector(dx: 0, dy: 1)) }
            s -= bottom
            if s <= corner {
                let k = s / r
                return Spot(along: along, at: CGPoint(x: w - r + r * sin(k), y: side + r * cos(k)), out: CGVector(dx: sin(k), dy: cos(k)))
            }
            return Spot(along: along, at: CGPoint(x: w, y: side - (s - corner)), out: CGVector(dx: 1, dy: 0))
        }
        self.spots = spots
        outline = Path { $0.addLines(spots.map(\.at)) }
    }

    func path(of wave: Wave, reach: Double) -> Path {
        let near = spots.filter { abs($0.along - wave.at) < wave.long * 2.6 }
        guard near.count > 1 else { return Path() }
        func moved(_ spot: Spot, _ by: Double) -> CGPoint {
            let x = (spot.along - wave.at) / wave.long, d = by * exp(-x * x)
            return CGPoint(x: spot.at.x + spot.out.dx * d, y: spot.at.y + spot.out.dy * d)
        }
        return Path { path in
            path.addLines(near.map { moved($0, wave.high * reach) } + near.reversed().map { moved($0, -3) })
            path.closeSubpath()
        }
    }
}
