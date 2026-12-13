import Foundation

/// What GitHub's answer says about its limits.
public struct Limits: Sendable, Equatable {
    public var remaining: Int?
    public var limit: Int?
    public var resets: Date?
    public var retryAfter: TimeInterval?

    /// Header names in lower case.
    public init(headers: [String: String]) {
        remaining = headers["x-ratelimit-remaining"].flatMap { Int($0) }
        limit = headers["x-ratelimit-limit"].flatMap { Int($0) }
        resets = headers["x-ratelimit-reset"].flatMap { TimeInterval($0) }.map { Date(timeIntervalSince1970: $0) }
        retryAfter = headers["retry-after"].flatMap { TimeInterval($0) }
    }

    /// When to ask again after an answer with this status. Nil when the limit is not the reason.
    public func blockedUntil(status: Int, now: Date) -> Date? {
        guard status == 403 || status == 429 else { return nil }
        if let retryAfter { return now.addingTimeInterval(retryAfter) }
        if remaining == 0, let resets { return max(resets, now.addingTimeInterval(5)) }
        // GitHub asks for a minute when it gives no time.
        return status == 429 ? now.addingTimeInterval(60) : nil
    }

    /// Less than a tenth of the hour's requests is left: go easy, others use them too.
    public var isLow: Bool {
        guard let remaining, let limit, limit >= 1000 else { return false }
        return remaining * 10 < limit
    }
}

public enum Pace {
    public static let normal: TimeInterval = 30
    public static let slow: TimeInterval = 120
    /// How often a repo's open PRs are read to find stacks, and GitHub's inbox for what you read.
    public static let pulls: TimeInterval = 300
    public static let inbox: TimeInterval = 60
    /// How often a quiet PR of yours is asked about its checks and conflicts: they do not count as an update of the PR.
    public static let states: TimeInterval = 105
}
