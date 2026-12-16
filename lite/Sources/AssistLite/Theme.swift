import SwiftUI

struct Theme {
    var ink, muted, line, background, selected, key, keyLine, good, bad, rail, dash, on, off, bone, ring, button, note, news, goodNews, badNews, goodTint, badTint, calmTint, calm, badge, onBadge, track, thumb: Color
    /// The check of a selected row, its tick, and how strong the light from it is at its middle and at 90 pt.
    var pick, onPick: Color
    var glow: (Double, Double)
    /// The ring of the cursor while the keyboard moves it: gray alone is too faint to follow.
    var focus: Color
    /// The thin edge of a picture, so a light one does not melt into the list.
    var photo: Color
    var edge, edgeOver, cap: Edge

    /// A line of light and shadow around a button or a key, instead of a gray border.
    struct Edge {
        var ring: Color
        var width: CGFloat = 1
        var near: Color
        var far = Color.clear
    }

    static let light = Theme(
        ink: Color(hex: 0x1d1d1f), muted: Color(hex: 0x5e5e66), line: Color(hex: 0xe2e2e6), background: Color(hex: 0xf7f7f8), selected: Color(hex: 0xe3e3e8),
        key: .white, keyLine: Color(hex: 0xcfcfd5), good: Color(hex: 0x1e7a3c), bad: Color(hex: 0xb3261e), rail: Color(hex: 0xc9c9cf), dash: Color(hex: 0xb4b4bc),
        on: Color(hex: 0x2f9e54), off: Color(hex: 0x8e8e94), bone: Color(hex: 0xe4e4e8), ring: .black.opacity(0.12), button: .white, note: Color(hex: 0xececf0),
        news: Color(hex: 0x8f3806), goodNews: Color(hex: 0x155c2d), badNews: Color(hex: 0xa11b14),
        goodTint: Color(hex: 0xd9eedf), badTint: Color(hex: 0xf6dedb), calmTint: Color(hex: 0xd8d8de), calm: Color(hex: 0x5a5a62),
        badge: Color(hex: 0xbb4a0d), onBadge: .white, track: Color(hex: 0xe6e6eb), thumb: .white,
        pick: Color(hex: 0x007783), onPick: .white, glow: (0.30, 0.13), focus: Color(hex: 0x7b7b84), photo: .black.opacity(0.1),
        edge: Edge(ring: .black.opacity(0.09), near: .black.opacity(0.12), far: .black.opacity(0.05)),
        edgeOver: Edge(ring: .black.opacity(0.14), near: .black.opacity(0.16), far: .black.opacity(0.08)),
        cap: Edge(ring: .black.opacity(0.22), width: 0.5, near: .black.opacity(0.12)))
    static let dark = Theme(
        ink: Color(hex: 0xededef), muted: Color(hex: 0xa3a3ab), line: Color(hex: 0x333338), background: Color(hex: 0x1f1f22), selected: Color(hex: 0x38383f),
        key: Color(hex: 0x2c2c31), keyLine: Color(hex: 0x4a4a52), good: Color(hex: 0x5fb87a), bad: Color(hex: 0xec7c74), rail: Color(hex: 0x4a4a52), dash: Color(hex: 0x6a6a73),
        on: Color(hex: 0x2f9e54), off: Color(hex: 0x5c5c64), bone: Color(hex: 0x313136), ring: Color(hex: 0x3d3d43), button: Color(hex: 0x2c2c31), note: Color(hex: 0x2a2a2e),
        news: Color(hex: 0xffb48a), goodNews: Color(hex: 0x8fdfa5), badNews: Color(hex: 0xffaaa3),
        goodTint: Color(hex: 0x1f3a29), badTint: Color(hex: 0x472624), calmTint: Color(hex: 0x46464e), calm: Color(hex: 0xc4c4cb),
        badge: Color(hex: 0xff9255), onBadge: Color(hex: 0x2b1204), track: Color(hex: 0x121214), thumb: Color(hex: 0x3d3d45),
        pick: Color(hex: 0x4fcbdb), onPick: Color(hex: 0x0b2427), glow: (0.34, 0.14), focus: Color(hex: 0x8c8c96), photo: .white.opacity(0.1),
        edge: Edge(ring: .white.opacity(0.1), near: .black.opacity(0.3)),
        edgeOver: Edge(ring: .white.opacity(0.17), near: .black.opacity(0.3)),
        cap: Edge(ring: .white.opacity(0.24), width: 0.5, near: .black.opacity(0.4)))

    static let orange = Color(nsColor: Hoop.ball)
    /// The light of a selected row.
    static let teal = Color(hex: 0x00b4c5)
    static let red = Color(hex: 0xc4302b)
}

extension EnvironmentValues {
    @Entry var theme = Theme.light
}

/// The face of a button or a key: its color, and the light around it.
struct Raised: View {
    var color: Color
    var edge: Theme.Edge
    var radius: CGFloat

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: radius)
        shape.fill(color.shadow(.drop(color: edge.near, radius: 1, y: 1)).shadow(.drop(color: edge.far, radius: 2, y: 2)))
            .background { shape.inset(by: -edge.width / 2).stroke(edge.ring, lineWidth: edge.width) }
    }
}

/// Where a click counts: some points more than shows, so that every button is 40 pt high for the mouse.
struct Reach { var x: CGFloat = 0, y: CGFloat = 0 }

/// A button takes no click outside its own frame. So it really is that large, and `reaching` takes the room back from around it.
protocol ReachingStyle: ButtonStyle { var reach: Reach { get } }

extension View {
    func look(_ style: some ReachingStyle) -> some View { buttonStyle(style).reaching(style.reach) }
    /// Inside the button.
    func reaches(_ reach: Reach) -> some View { padding(.horizontal, reach.x).padding(.vertical, reach.y).contentShape(.rect) }
    /// Around the button, so nothing next to it moves.
    func reaching(_ reach: Reach) -> some View { padding(.horizontal, -reach.x).padding(.vertical, -reach.y) }
}

/// A key, such as ⌘ R, next to what it does.
struct Keys: View {
    @Environment(\.theme) private var theme
    var keys: [String]
    /// 16 pt, for a line of 12 pt text.
    var isSmall = false
    init(_ keys: String...) { self.keys = keys }
    init(_ keys: [String], isSmall: Bool = false) { (self.keys, self.isSmall) = (keys, isSmall) }

    var body: some View {
        let size: CGFloat = isSmall ? 16 : 18, radius: CGFloat = isSmall ? 4 : 5
        HStack(spacing: isSmall ? 2 : 3) {
            ForEach(Array(keys.enumerated()), id: \.offset) { _, key in
                Text(key.replacing(" ", with: "\u{a0}")).font(.system(size: isSmall ? 10.5 : 11, weight: .medium)).foregroundStyle(theme.muted).lineLimit(1).fixedSize()
                    .padding(.horizontal, isSmall ? 3 : 4).frame(minWidth: size).frame(height: size)
                    .background { Raised(color: theme.key, edge: theme.cap, radius: radius) }
            }
        }
        .accessibilityHidden(true)
    }
}

/// A button that stands out a little.
struct PushStyle: ReachingStyle {
    @Environment(\.theme) private var theme
    @State private var isOver = false
    var isMain = false
    /// 26 pt, with a key at its end.
    var isSmall = false
    /// An icon or a key at one of its ends needs less room than a word.
    var start: CGFloat?
    var end: CGFloat?
    private var height: CGFloat { isMain ? 32 : isSmall ? 26 : 28 }
    var reach: Reach { Reach(y: (40 - height) / 2) }

    func makeBody(configuration: Configuration) -> some View {
        let radius: CGFloat = isSmall ? 9 : 7
        configuration.label.font(.system(size: 12, weight: isSmall ? .medium : .semibold)).lineLimit(1).fixedSize()
            .foregroundStyle(isMain ? theme.background : theme.ink)
            .padding(.leading, start ?? (isSmall ? 10 : 11)).padding(.trailing, end ?? (isSmall ? 5 : 11)).frame(height: height)
            .background {
                if isMain { RoundedRectangle(cornerRadius: radius).fill(theme.ink) } else { Raised(color: theme.button, edge: isOver ? theme.edgeOver : theme.edge, radius: radius) }
            }
            .modifier(Press(isPressed: configuration.isPressed))
            .reaches(reach).onHover { isOver = $0 }
    }
}

/// Quits the app, from the bottom right of the list and of Settings. It has no key, so nothing quits by accident.
struct QuitButton: View {
    var body: some View { Button("Quit") { NSApp.terminate(nil) }.look(Style()).help("Quit assist lite").accessibilityLabel("Quit assist lite") }

    private struct Style: ReachingStyle {
        let reach = Reach(y: 6)
        func makeBody(configuration: Configuration) -> some View {
            configuration.label.font(.system(size: 12, weight: .semibold)).lineLimit(1).fixedSize().foregroundStyle(.white)
                .padding(.horizontal, 11).frame(height: 28).background(Theme.red, in: .rect(cornerRadius: 7))
                .modifier(Press(isPressed: configuration.isPressed)).reaches(reach)
        }
    }
}

/// A button that only shows its shape under the pointer.
struct QuietStyle: ReachingStyle {
    @Environment(\.theme) private var theme
    @State private var isOver = false
    var radius: CGFloat = 7
    /// How far a click counts around it.
    var reach = Reach()
    /// Not for a whole line of the list.
    var givesWay = true
    /// One of the icons in the header, 32 pt with 8 pt between them.
    @MainActor static let icon = QuietStyle(radius: 6, reach: Reach(x: 4, y: 4))

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(isOver || configuration.isPressed ? theme.selected : .clear, in: .rect(cornerRadius: radius))
            .modifier(Press(isPressed: givesWay && configuration.isPressed))
            .reaches(reach).onHover { isOver = $0 }
    }
}

struct SwitchStyle: ToggleStyle {
    @Environment(\.theme) private var theme
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var isStill

    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 16) {
                configuration.label.frame(maxWidth: .infinity, alignment: .leading)
                Capsule().fill(configuration.isOn ? theme.on : theme.off).frame(width: 40, height: 24)
                    .overlay(alignment: configuration.isOn ? .trailing : .leading) { Circle().fill(.white).shadow(color: .black.opacity(0.3), radius: 1, y: 1).padding(2) }
                    .animation(isStill ? nil : Motion.glide(0.18), value: configuration.isOn)
                    .opacity(isEnabled ? 1 : 0.45)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
    }
}

/// The line icons of the design, on a 24-unit grid.
struct Mark: Shape {
    enum Kind { case settings, refresh, stack, repository, link, open, chain, back, caret, again, mention, comment, check, changes, clock, draft, cross, warning, moon, sun, quiet, choose, pin, copy }
    var kind: Kind

    func path(in rect: CGRect) -> Path {
        var p = Path()
        func line(_ points: (Double, Double)...) { p.addLines(points.map { CGPoint(x: $0.0, y: $0.1) }) }
        switch kind {
        case .settings:
            line((4, 7), (13, 7)); line((19, 7), (20, 7)); line((4, 17), (5, 17)); line((11, 17), (20, 17))
            p.addEllipse(in: CGRect(x: 13, y: 4, width: 6, height: 6))
            p.addEllipse(in: CGRect(x: 5, y: 14, width: 6, height: 6))
        case .refresh:
            p.addArc(center: CGPoint(x: 12, y: 12), radius: 8, startAngle: .degrees(-7), endAngle: .degrees(22), clockwise: true)
            line((20, 4), (20, 11), (13, 11))
        case .stack:
            line((12, 3), (3, 8), (12, 13), (21, 8), (12, 3)); line((3, 13), (12, 18), (21, 13))
        case .repository:
            // A book, as on GitHub.
            func to(_ x: Double, _ y: Double) { p.addLine(to: CGPoint(x: x, y: y)) }
            func corner(_ x: Double, _ y: Double, to end: CGPoint, _ radius: Double) { p.addArc(tangent1End: CGPoint(x: x, y: y), tangent2End: end, radius: radius) }
            p.move(to: CGPoint(x: 5, y: 19.5))
            corner(5, 3, to: CGPoint(x: 19, y: 3), 2); to(19, 3); to(19, 17)
            corner(5, 17, to: CGPoint(x: 5, y: 19.5), 2); to(5, 19.5)
            corner(5, 21, to: CGPoint(x: 19, y: 21), 1.5); to(19, 21); to(19, 17)
            line((9, 7), (15, 7))
        case .link: line((8, 16), (17, 7)); line((9, 7), (17, 7), (17, 15))
        case .open: line((14, 4), (20, 4), (20, 10)); line((20, 4), (11, 13)); line((18, 14), (18, 20), (4, 20), (4, 6), (10, 6))
        case .chain:
            line((9, 15), (15, 9))
            for side in [1.0, -1] {
                // Half of a link: two straight sides and a round end.
                func at(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: 12 + side * x, y: 12 + side * y) }
                p.move(to: at(-1, -5.5)); p.addLine(to: at(0.5, -7))
                p.addArc(center: at(3.35, -4.15), radius: 4.03, startAngle: .degrees(side > 0 ? 225 : 45), endAngle: .degrees(side > 0 ? 45 : 225), clockwise: false)
                p.addLine(to: at(4.7, 0.2))
            }
        case .back: line((15, 5), (8, 12), (15, 19))
        case .caret: line((8, 4), (18, 12), (8, 20))
        case .again:
            p.addArc(center: CGPoint(x: 12, y: 12), radius: 8, startAngle: .degrees(-4), endAngle: .degrees(45), clockwise: true)
            line((20, 5), (20, 11.5), (13.5, 11.5))
        case .mention:
            p.move(to: CGPoint(x: 16, y: 8))
            p.addArc(center: CGPoint(x: 19, y: 13), radius: 3, startAngle: .degrees(180), endAngle: .zero, clockwise: true)
            p.addArc(center: CGPoint(x: 12, y: 12), radius: 10, startAngle: .zero, endAngle: .degrees(53), clockwise: true)
            p.addEllipse(in: CGRect(x: 8, y: 8, width: 8, height: 8))
        case .comment:
            line((5, 5.5), (19, 5.5), (19, 15.5), (11.5, 15.5), (8, 19), (8, 15.5), (5, 15.5))
            p.closeSubpath()
        case .check: line((5.5, 12.5), (9.7, 16.7), (18.5, 8))
        case .changes: line((12, 4.5), (12, 13.5)); line((7.5, 9), (16.5, 9)); line((7.5, 19), (16.5, 19))
        case .clock:
            p.addEllipse(in: CGRect(x: 3.5, y: 3.5, width: 17, height: 17))
            line((12, 7.5), (12, 12), (15, 14))
        case .draft:
            line((5.5, 18.5), (6.3, 14.7), (15.5, 5.5), (18.5, 8.5), (9.3, 17.7))
            p.closeSubpath()
        case .cross: line((7, 7), (17, 17)); line((17, 7), (7, 17))
        case .warning: line((12, 5.5), (12, 13.5)); line((12, 18.3), (12, 18.5))
        case .moon:
            // The outer circle, and the one that cuts into it.
            p.addArc(center: CGPoint(x: 11.82, y: 12.18), radius: 8.5, startAngle: .degrees(254.1), endAngle: .degrees(15.9), clockwise: true)
            p.addArc(center: CGPoint(x: 17.68, y: 6.32), radius: 8.5, startAngle: .degrees(74.1), endAngle: .degrees(195.9), clockwise: false)
            p.closeSubpath()
        case .sun:
            p.addEllipse(in: CGRect(x: 8, y: 8, width: 8, height: 8))
            for (x, y) in [(0.0, 1.0), (1, 0), (0, -1), (-1, 0), (0.71, 0.71), (0.71, -0.71), (-0.71, 0.71), (-0.71, -0.71)] { line((12 + 7.5 * x, 12 + 7.5 * y), (12 + 9 * x, 12 + 9 * y)) }
        case .quiet:
            // A bell, crossed out.
            line((6, 17), (6, 11))
            p.addArc(center: CGPoint(x: 12, y: 11), radius: 6, startAngle: .degrees(180), endAngle: .degrees(-54.5), clockwise: false)
            line((18, 11.5), (18, 17), (9, 17)); line((10.5, 20.5), (13.5, 20.5)); line((4, 4), (20, 20))
        case .choose: line((7, 9), (12, 4), (17, 9)); line((7, 15), (12, 20), (17, 15))
        case .pin:
            line((8, 3.5), (9.5, 3.5), (9.5, 10), (6, 15), (18, 15), (14.5, 10), (14.5, 3.5), (16, 3.5), (8, 3.5))
            line((12, 15), (12, 21))
        case .copy:
            p.addRect(CGRect(x: 9, y: 9, width: 11, height: 11))
            line((15, 5), (15, 4), (4, 4), (4, 15), (5, 15))
        }
        return p.applying(CGAffineTransform(scaleX: rect.width / 24, y: rect.height / 24))
    }
}

struct Icon: View {
    /// How thick its lines are, as thick as those of the text beside it.
    enum Weight: CGFloat { case regular = 1.2, semibold = 1.5, large = 1.75 }
    var kind: Mark.Kind
    var size: CGFloat
    var weight = Weight.regular

    var body: some View {
        Mark(kind: kind).stroke(style: StrokeStyle(lineWidth: weight.rawValue, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size).accessibilityHidden(true)
    }
}
