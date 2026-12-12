import AppKit

/// Soft light that rises from the edge of the notch in a few long, low waves. Each one drifts,
/// swells and changes strength at its own pace, and it never repeats.
///
/// The light is worked out point by point in a small bitmap. That looks the same as blurred shapes
/// and takes a fraction of the work, which matters because it can run until you come back.
final class GlowView: NSView {
    /// Room around the black shape for the light.
    nonisolated static let margin: CGFloat = 48
    let shape: CGSize
    private let light: Light
    private var timer: Timer?

    init(shape: CGSize) {
        self.shape = shape
        light = Light(shape)
        super.init(frame: CGRect(x: 0, y: 0, width: light.width, height: light.height))
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        layer?.contentsGravity = .resize
        // With Reduce Motion the light stays still.
        layer?.contents = light.image(at: 5)
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
        timer?.invalidate()
        timer = nil
        guard window != nil, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { return }
        // 20 frames a second: the light is slow and soft, so more would only cost power.
        let timer = Timer(timeInterval: 1 / 20, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.step() } }
        timer.tolerance = 0.01
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        step()
    }

    private func step() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer?.contents = light.image(at: ProcessInfo.processInfo.systemUptime)
        CATransaction.commit()
    }
}

/// One wave at one moment.
struct Wave {
    static let count = 6
    /// Its middle, along the edge.
    var at: Double
    var long: Double
    var high: Double
    var strength: Double

    init(_ i: Int, along length: Double, at t: Double) {
        let turn = Double(i) * 1.7 + 1
        let size = 0.5 + 0.5 * Wave.drift(t * 1.2, turn + 11), strong = 0.5 + 0.5 * Wave.drift(t * 1.5, turn + 23)
        at = length * ((Double(i) + 0.5) / Double(Wave.count) + 0.22 * Wave.drift(t, turn))
        long = 21 + 8 * Wave.drift(t * 0.8, turn + 5)
        high = 4 + 15 * size
        strength = 0.12 + 0.88 * strong * strong * (3 - 2 * strong)
    }

    /// Slow, uneven change between -1 and 1. Every seed gives a different course.
    private static func drift(_ t: Double, _ seed: Double) -> Double {
        0.5 * sin(0.37 * t + seed * 2.4) + 0.3 * sin(0.61 * t + seed * 5.1 + 1.3 * sin(0.19 * t + seed)) + 0.2 * sin(1.03 * t + seed * 3.7)
    }
}

/// The light around a black shape whose top edge is the edge of the screen. One pixel per point.
struct Light {
    private struct Spot {
        var pixel: Int
        /// How far along the left side, the bottom and the right side, and how far out from there.
        var along: Double
        var out: Double
    }

    let width: Int, height: Int
    private let length: Double
    private let spots: [Spot]
    /// Deep orange, the ball's orange, light orange.
    private static let shades: [SIMD3<Double>] = [0xd24e12, 0xee7a36, 0xffb067].map { hex in
        SIMD3(Double(hex >> 16 & 255), Double(hex >> 8 & 255), Double(hex & 255)) / 255
    }
    /// A wave is three shapes of falling height, so it fades out toward its tip.
    private static let layers: [(reach: Double, blur: Double, opacity: Double)] = [(1, 3.4, 0.26), (0.66, 2.2, 0.34), (0.34, 1.1, 0.5)]

    init(_ shape: CGSize, radius r: Double = 10) {
        let m = Double(GlowView.margin), w = shape.width, h = shape.height
        let side = h - r, corner = Double.pi * r / 2, all = 2 * side + 2 * corner + w - 2 * r
        let width = Int(w + 2 * m), height = Int(h + m)
        var spots: [Spot] = []
        for row in 0..<height {
            for column in 0..<width {
                let x = Double(column) + 0.5 - m, y = Double(row) + 0.5
                // The shape is symmetric: measure from the nearer side.
                let isLeft = x < w / 2, inward = isLeft ? x : w - x
                var along: Double, out: Double
                if y <= side {
                    (along, out) = (y, -inward)
                } else if inward >= r {
                    (along, out) = (side + corner + inward - r, y - h)
                } else {
                    let dx = r - inward, dy = y - side
                    (along, out) = (side + r * atan2(dy, dx), (dx * dx + dy * dy).squareRoot() - r)
                }
                if !isLeft { along = all - along }
                // The shape covers what is further in.
                if out > -4, out < 30 { spots.append(Spot(pixel: row * width + column, along: along, out: out)) }
            }
        }
        (self.width, self.height, length, self.spots) = (width, height, all, spots)
    }

    func image(at t: Double) -> CGImage? {
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let waves = (0..<Wave.count).map { Wave($0, along: length, at: t) }
        // The highest point any light reaches now, with its blur.
        let reach = waves.map(\.high).max()! + 10
        for spot in spots where spot.out < reach {
            // A faint line that is always there, so the edge never goes dark between waves.
            var alpha = 0.3 * Light.soft(1.2 - abs(spot.out))
            var color = Light.shades[1] * alpha
            for (i, wave) in waves.enumerated() {
                let x = (spot.along - wave.at) / wave.long
                // Beyond its ends, or above it.
                guard abs(x) < 2.6, spot.out < wave.high + 10 else { continue }
                let bump = exp(-x * x)
                for layer in Light.layers {
                    let top = (wave.high * layer.reach * bump - spot.out) / layer.blur
                    guard top > -3 else { continue }
                    // Between the top of the wave and 3 points inside the edge.
                    let a = layer.opacity * wave.strength * (Light.soft(top) - Light.soft(-(spot.out + 3 * bump) / layer.blur))
                    color = color * (1 - a) + Light.shades[i % 3] * a
                    alpha = alpha * (1 - a) + a
                }
            }
            let at = spot.pixel * 4
            for c in 0..<3 { pixels[at + c] = UInt8(color[c] * 255) }
            pixels[at + 3] = UInt8(alpha * 255)
        }
        guard let data = CGDataProvider(data: Data(pixels) as CFData), let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: data, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// How much light a blurred edge lets through, `z` blurs inside of it.
    private static func soft(_ z: Double) -> Double {
        z <= -4 ? 0 : z >= 4 ? 1 : table[Int((z + 4) * 64)]
    }

    private static let table = (0..<512).map { 1 / (1 + exp(-1.702 * ((Double($0) + 0.5) / 64 - 4))) }
}
