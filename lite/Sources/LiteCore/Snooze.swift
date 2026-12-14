import Foundation

/// How long Snooze puts a PR off.
public enum Nap: Int, CaseIterable, Sendable {
    case fourHours = 4, eightHours = 8, day = 24, twoDays = 48, threeDays = 72, week = 168

    public var seconds: TimeInterval { Double(rawValue) * 3600 }

    public var name: String {
        switch self {
        case .fourHours, .eightHours, .day: "\(rawValue) hours"
        case .twoDays, .threeDays: "\(rawValue / 24) days"
        case .week: "1 week"
        }
    }

    /// For the keys in the footer.
    public var short: String {
        switch self {
        case .fourHours, .eightHours, .day: "\(rawValue)h"
        case .twoDays, .threeDays: "\(rawValue / 24)d"
        case .week: "1w"
        }
    }
}

/// A PR you put off. It waits on top of Reviewed, and nothing on it notifies you until then.
public struct Snooze: Codable, Hashable, Sendable {
    public var since: Date
    public var until: Date

    /// "35m left", "23h left", "3d left". Never less than is left.
    public func left(at now: Date) -> String {
        let minutes = max(1, Int((until.timeIntervalSince(now) / 60).rounded(.up))), hours = (minutes + 59) / 60
        return if minutes < 60 { "\(minutes)m left" } else if hours <= 24 { "\(hours)h left" } else { "\((hours + 23) / 24)d left" }
    }
}

extension Memory {
    public mutating func snooze(_ key: Key, for nap: Nap, now: Date) {
        snoozed[key] = Snooze(since: now, until: now.addingTimeInterval(nap.seconds))
    }

    /// Puts it back as it was.
    public mutating func unsnooze(_ key: Key) { snoozed[key] = nil }

    /// Ends the snoozes whose time is up. Those PRs come back with a dot. True when there were any.
    @discardableResult
    public mutating func wake(now: Date) -> Bool {
        let over = snoozed.filter { $0.value.until <= now }
        for (key, snooze) in over {
            snoozed[key] = nil
            woken[key] = snooze.until
        }
        return !over.isEmpty
    }
}
