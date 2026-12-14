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

/// Two fingers on the trackpad. Sideways they move the row under the pointer, any other way they move the list.
public struct Fingers: Sendable {
    public enum Phase: Sendable {
        case began, moved, ended, cancelled
        /// What goes on for a while after the fingers left.
        case glides
    }
    public enum Step: Equatable, Sendable {
        /// Not a swipe: the list gets it.
        case list
        /// It just turned out to be a swipe, of the row that is under the pointer now.
        case start(Double)
        case move(Double)
        case letGo, cancel, glide
    }

    private var x = 0.0, y = 0.0
    private var isSideways: Bool?
    private var place = (x: 0.0, y: 0.0)
    private var isOver = true

    public init() {}

    /// A list that is scrolling can keep the beginning or the end of a movement to itself. So a movement after the last one
    /// ended is a new one, and so is one in another place: the pointer stands still while two fingers move.
    public mutating func feel(_ phase: Phase, x dx: Double = 0, y dy: Double = 0, at point: (x: Double, y: Double)) -> Step {
        let jumped = max(abs(point.x - place.x), abs(point.y - place.y)) > 3
        if phase == .began || phase == .moved && (isOver || jumped) {
            self = Fingers()
            isOver = false
        }
        place = point
        switch phase {
        case .glides:
            isOver = true
            return isSideways == true ? .glide : .list
        case .ended, .cancelled:
            defer { isOver = true }
            return isOver || isSideways != true ? .list : phase == .ended ? .letGo : .cancel
        case .began, .moved:
            if let isSideways { return isSideways ? .move(dx) : .list }
            x += dx
            y += dy
            guard max(abs(x), abs(y)) >= 2 else { return .list }
            isSideways = abs(x) > abs(y)
            return isSideways == true ? .start(x) : .list
        }
    }
}
