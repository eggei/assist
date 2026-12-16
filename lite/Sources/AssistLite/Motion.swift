import AppKit
import SwiftUI

/// How things move. Every animation starts from where things are, so a second key always takes over from the first.
/// Nothing moves for the cursor, the tabs, the keys that show while ⌘ is held, or opening by shortcut: you do those all day.
@MainActor
enum Motion {
    /// For the pictures of every state, which show how things end.
    static var isStill = false
    /// Reduce Motion in System Settings turns all of it off.
    static var isOff: Bool { isStill || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    /// Fast at first, with a soft end.
    static let curve: (Double, Double, Double, Double) = (0.2, 0, 0, 1)
    static func glide(_ seconds: TimeInterval) -> Animation { .timingCurve(curve.0, curve.1, curve.2, curve.3, duration: seconds) }

    /// The same for what is not SwiftUI.
    static var timing: CAMediaTimingFunction { CAMediaTimingFunction(controlPoints: Float(curve.0), Float(curve.1), Float(curve.2), Float(curve.3)) }

    /// Rows and the end of the list going to their new places.
    static let close: TimeInterval = 0.22
    /// What leaves fades first, so no text runs through other text. Then the rest closes up.
    static let wait: TimeInterval = 0.07
    /// Leaving is faster than coming in: you are done with it.
    static let leave = Animation.easeOut(duration: 0.12)
    static let light = Animation.easeOut(duration: 0.16)

    /// One change of the list, which its window goes along with.
    @MainActor
    final class Change {
        let delay: TimeInterval
        init(delay: TimeInterval) { self.delay = delay }
        var animation: Animation { Motion.glide(Motion.close).delay(delay) }
        /// Until everything is in its place, with some room for a late frame.
        var lasts: TimeInterval { delay + Motion.close + 0.1 }
    }
}

extension Transaction {
    /// Something leaves in this change, so the rest waits for a moment.
    @Entry var waits = false
}

extension View {
    /// Gives `look` its own pace, if this change is one that moves at all.
    func paced(_ animation: Animation, @ViewBuilder _ look: (PlaceholderContentView<Self>) -> some View) -> some View {
        transaction({ if $0.animation != nil { $0.animation = animation } }, body: look)
    }

    /// The cursor goes from row to row at once, also in a change that moves the rows.
    func isCursor(_ isOn: Bool) -> some View { opacity(isOn ? 1 : 0).animation(nil, value: isOn) }

    /// A number that rolls up or down to its new value.
    func rolls(_ count: Int) -> some View { contentTransition(.numericText(value: Double(count))).animation(Motion.isOff ? nil : Motion.glide(0.2), value: count) }
}

/// Fades in and out, a little blurred and out of place.
struct Soft: Transition {
    var scale = 1.0
    /// Where it comes from, and where it goes.
    var from: CGFloat = 0, to: CGFloat = 0
    var blur: CGFloat = 4
    /// Comes in after the others have made room.
    var isRow = false

    /// A row, a stack or a repository.
    static let row = Soft(from: -4, to: -4, isRow: true)
    /// The check of a selected row, and the orange dot.
    static let mark = Soft(scale: 0.25)
    /// The bar under the list while rows are selected.
    static let bar = Soft(from: 8, to: 4, blur: 0)
    /// What the footer says.
    static let line = Soft(from: 2, to: 2, blur: 2)

    func body(content: Content, phase: TransitionPhase) -> some View {
        let isIn = phase.isIdentity
        content.transaction({ change in
            guard change.animation != nil else { return }
            change.animation = isIn ? Motion.glide(0.2).delay(isRow ? 0.09 + (change.waits ? Motion.wait : 0) : 0) : Motion.leave
        }) {
            $0.opacity(isIn ? 1 : 0).scaleEffect(isIn ? 1 : scale).offset(y: isIn ? 0 : phase == .willAppear ? from : to).blur(radius: isIn ? 0 : blur)
        }
    }
}

/// Comes in once, with the page or the empty list it is a part of.
struct Arrives: ViewModifier {
    var x: CGFloat = 0, y: CGFloat = 0, blur: CGFloat = 0
    /// Nil when it is just there.
    var animation: Animation?
    @State private var hasArrived = false

    func body(content: Content) -> some View {
        let isIn = hasArrived || animation == nil
        content.opacity(isIn ? 1 : 0).offset(x: isIn ? 0 : x, y: isIn ? 0 : y).blur(radius: isIn ? 0 : blur)
            .onAppear { withAnimation(animation) { hasArrived = true } }
    }
}

/// A button gives way a little while it is pressed. Rows do not: they are too wide for it.
struct Press: ViewModifier {
    var isPressed: Bool
    @Environment(\.accessibilityReduceMotion) private var isStill

    func body(content: Content) -> some View {
        content.scaleEffect(isPressed ? 0.96 : 1).animation(isStill ? nil : Motion.glide(0.14), value: isPressed)
    }
}
