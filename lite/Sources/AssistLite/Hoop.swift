import AppKit
import SwiftUI

/// The icon: a basketball in a hoop, seen from above, on a 100-unit grid. Without the ball,
/// nothing is waiting.
enum Hoop {
    static let ball = NSColor(hex: 0xe06a2c)
    private static let hook = 41.0
    /// How far each row of knots is from the middle.
    private static let rows = [1, 0.64, 0.53, 0.455, 0.40, 0.35]

    enum Net {
        /// Only the first row shows around the ball.
        case behindBall
        case small
        /// For the empty list, drawn large.
        case full

        var shape: (hooks: Int, rows: Int, width: Double) {
            switch self {
            case .behindBall: (8, 2, 2.9)
            case .small: (8, 4, 2.4)
            case .full: (12, 6, 1.7)
            }
        }
    }

    /// Every hook drops two cords, and each cord crosses its neighbors row by row until an open ring is left.
    static func net(_ net: Net) -> CGPath {
        let (hooks, count, _) = net.shape
        let step = 2 * Double.pi / Double(hooks), path = CGMutablePath()
        for i in 0..<hooks {
            for side in [-1.0, 1] {
                let points = rows.prefix(count).enumerated().map { k, r in
                    let turn = k == 0 ? 1.6 / hook : Double(k) * step / 2
                    let a = -Double.pi / 2 + Double(i) * step + side * turn
                    return CGPoint(x: 50 + hook * r * cos(a), y: 50 + hook * r * sin(a))
                }
                path.move(to: points[0])
                for k in 0..<points.count - 1 {
                    let a = points[max(k - 1, 0)], b = points[k], c = points[k + 1], d = points[min(k + 2, points.count - 1)]
                    path.addCurve(
                        to: c, control1: CGPoint(x: b.x + (c.x - a.x) / 7, y: b.y + (c.y - a.y) / 7),
                        control2: CGPoint(x: c.x - (d.x - b.x) / 7, y: c.y - (d.y - b.y) / 7))
                }
            }
        }
        return path
    }

    static func draw(in context: CGContext, rect: CGRect, ink: NSColor, ball: NSColor?, net: Net = .small) {
        let net = ball == nil ? net : .behindBall
        context.saveGState()
        context.translateBy(x: rect.minX, y: rect.minY)
        context.scaleBy(x: rect.width / 100, y: rect.height / 100)
        context.setStrokeColor(ink.cgColor)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.setLineWidth(net.shape.width)
        context.addPath(self.net(net))
        context.strokePath()
        if let ball {
            context.setFillColor(ball.cgColor)
            context.fillEllipse(in: CGRect(x: 22, y: 22, width: 56, height: 56))
        }
        context.setLineWidth(8)
        context.strokeEllipse(in: CGRect(x: 6, y: 6, width: 88, height: 88))
        context.restoreGState()
    }

    /// For the menu bar. The ring follows the color of the bar.
    static func image(size: CGFloat, ball: NSColor?) -> NSImage {
        let image = NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            draw(in: context, rect: rect, ink: .labelColor, ball: ball)
            return true
        }
        image.cacheMode = .never
        return image
    }

    /// The app's icon: the hoop on a dark tile, in Apple's icon grid.
    static func appIcon() -> Data? {
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 1024, pixelsHigh: 1024, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0), let context = NSGraphicsContext(bitmapImageRep: bitmap)?.cgContext
        else { return nil }
        context.addPath(CGPath(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerWidth: 186, cornerHeight: 186, transform: nil))
        context.clip()
        let colors = [NSColor(hex: 0x3a3a40).cgColor, NSColor(hex: 0x17171a).cgColor] as CFArray
        if let shade = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0, 1]) {
            context.drawLinearGradient(shade, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])
        }
        draw(in: context, rect: CGRect(x: 222, y: 222, width: 580, height: 580), ink: .white, ball: ball)
        return bitmap.representation(using: .png, properties: [:])
    }
}

struct HoopView: View {
    var size: CGFloat
    var ink: Color
    var ball: Color?
    var net = Hoop.Net.small

    var body: some View {
        Canvas { context, size in
            context.withCGContext { Hoop.draw(in: $0, rect: CGRect(origin: .zero, size: size), ink: NSColor(ink), ball: ball.map { NSColor($0) }, net: net) }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

extension NSColor {
    convenience init(hex: Int) {
        self.init(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
}

extension Color {
    init(hex: Int) { self.init(nsColor: NSColor(hex: hex)) }
}
