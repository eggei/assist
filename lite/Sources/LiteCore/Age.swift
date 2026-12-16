import Foundation

/// How long ago the list was checked.
public struct Age: Equatable, Sendable {
    private var seconds: Int

    public init(of date: Date, now: Date) { seconds = max(0, Int(now.timeIntervalSince(date))) }

    /// In the header: "just now", "12s ago", "4m ago", "2h ago". It never breaks in two.
    public var short: String {
        switch seconds {
        case ..<5: "just now"
        case ..<60: "\(seconds)s\u{a0}ago"
        case ..<3600: "\(seconds / 60)m\u{a0}ago"
        default: "\(seconds / 3600)h\u{a0}ago"
        }
    }

    /// In a sentence, and for VoiceOver, which should not count seconds: "less than a minute ago", "4 min ago".
    public var long: String {
        switch seconds {
        case ..<60: "less than a minute ago"
        case ..<3600: "\(seconds / 60) min ago"
        default: "\(seconds / 3600) h ago"
        }
    }
}
