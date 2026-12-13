/// How far a row follows the fingers, and what happens when they let go. Right is positive, and shows the button on the left.
public struct Swipe: Equatable, Sendable {
    public enum Side: Sendable { case left, right }
    public enum End: Equatable, Sendable {
        case close
        /// The button stays next to the row.
        case open(Side)
        case act(Side)
    }

    /// Between the row and its button.
    public static let gap = 6.0
    /// A shorter swipe springs back.
    static let least = 36.0

    /// The row's own width.
    public var width: Double
    /// The widths of the buttons. Nil where the row has none.
    public var left: Double?
    public var right: Double?

    public init(width: Double, left: Double?, right: Double?) {
        self.width = width
        self.left = left
        self.right = right
    }

    public func side(at x: Double) -> Side? { x > 0 && left != nil ? .left : x < 0 && right != nil ? .right : nil }

    /// Where the row is when the fingers have gone to `reach`. Without a button it only gives a little.
    public func offset(for reach: Double) -> Double {
        let most = max(0, width - 8)
        return min(max(side(at: reach) == nil ? reach * 0.18 : reach, -most), most)
    }

    /// From here on, letting go runs the action.
    public func acts(at x: Double) -> Bool { side(at: x) != nil && abs(x) > width / 2 }

    public func end(at x: Double) -> End {
        guard let side = side(at: x), abs(x) > Swipe.least else { return .close }
        return acts(at: x) ? .act(side) : .open(side)
    }

    /// Where the row rests with a button open.
    public func rest(_ side: Side) -> Double {
        switch side {
        case .left: (left ?? 0) + Swipe.gap
        case .right: -(right ?? 0) - Swipe.gap
        }
    }
}
