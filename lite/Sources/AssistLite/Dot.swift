import AppKit
import SwiftUI

/// The indicator at the notch and in the menu bar: the ring of the hoop with a dot of light in it, on a 100-unit grid.
enum Dot {
    /// Something waits on you.
    case waiting
    /// Nothing does.
    case clear
    /// The count is old.
    case stale
    /// There is nothing to say yet: the first check is not done, or GitHub CLI is signed out.
    case none

    /// From the middle of the dot to its edge. The last one is also the color of the halo.
    private var shades: [NSColor] {
        switch self {
        case .waiting: [NSColor(hex: 0xffe3cd), NSColor(hex: 0xff8a3d), Hoop.ball]
        case .clear: [NSColor(hex: 0xd9ffe6), NSColor(hex: 0x46dc78), NSColor(hex: 0x2fb35c)]
        case .stale, .none: []
        }
    }

    func draw(in context: CGContext, rect: CGRect, ink: NSColor, gray: NSColor) {
        context.saveGState()
        context.translateBy(x: rect.minX, y: rect.minY)
        context.scaleBy(x: rect.width / 100, y: rect.height / 100)
        func circle(_ radius: Double) -> CGRect { CGRect(x: 50 - radius, y: 50 - radius, width: 2 * radius, height: 2 * radius) }
        func shine(_ colors: [NSColor], _ stops: [CGFloat], radius: Double) {
            guard let light = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors.map(\.cgColor) as CFArray, locations: stops) else { return }
            context.drawRadialGradient(light, startCenter: CGPoint(x: 50, y: 50), startRadius: 0, endCenter: CGPoint(x: 50, y: 50), endRadius: radius, options: [])
        }
        if let base = shades.last {
            shine([0.8, 0.8, 0.35, 0].map { base.withAlphaComponent($0) }, [0, 0.5, 0.72, 1], radius: 40)
            shine(shades, [0, 0.5, 1], radius: 19)
        }
        if self == .stale {
            context.setFillColor(gray.cgColor)
            context.fillEllipse(in: circle(18))
        }
        context.setStrokeColor(ink.cgColor)
        context.setLineWidth(8)
        context.strokeEllipse(in: circle(44))
        context.restoreGState()
    }

    /// For the menu bar. The ring and the gray dot follow the color of the bar.
    func image(size: CGFloat) -> NSImage {
        let image = NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            draw(in: context, rect: rect, ink: .labelColor, gray: NSColor(hex: NSAppearance.currentDrawing().bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? 0xa3a3ab : 0x5e5e66))
            return true
        }
        image.cacheMode = .never
        return image
    }
}

extension AppModel {
    var dot: Dot {
        if isSignedOut { .none } else if isStale { .stale } else if isFirstCheck { .none } else if board.count > 0 { .waiting } else { .clear }
    }

    /// What stands next to the dot.
    var mark: String? { isSignedOut ? "!" : board.count > 0 ? "\(board.count)" : nil }
}

/// The black tab that makes the notch wider on the left, with the dot and the number.
struct PillView: View {
    var dot: Dot
    var mark: String?
    var height: CGFloat

    /// How much wider it makes the notch.
    static func wing(_ mark: String?) -> CGFloat { mark.map { 48 + 9 * CGFloat($0.count) } ?? 44 }

    var body: some View {
        HStack(spacing: 3) {
            Canvas { context, size in
                context.withCGContext { dot.draw(in: $0, rect: CGRect(origin: .zero, size: size), ink: .white, gray: NSColor(hex: 0x8e8e94)) }
            }
            .frame(width: 20, height: 20)
            if let mark { Text(mark).font(.system(size: 14, weight: .semibold)).monospacedDigit().fixedSize().rolls(Int(mark) ?? 0) }
        }
        .foregroundStyle(.white).opacity(dot == .stale ? 0.55 : 1)
        .padding(.leading, 12).frame(width: PillView.wing(mark), height: height, alignment: .leading)
    }
}
