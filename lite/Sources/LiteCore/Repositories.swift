import Foundation

public enum Tab: String, Codable, Sendable { case reviews, mine }

/// The PRs of one repository on a tab. The list shows each under a heading that folds.
public struct Repository: Identifiable, Hashable, Sendable {
    /// "owner/repo".
    public var id: String
    /// Rows with something that happened, newest first.
    public var news: [Row] = []
    /// The rest, with stacks together.
    public var groups: [Group] = []

    public var rows: [Row] { news + groups.flatMap(\.rows) }
    /// How many rows have a dot. The heading says so while they are folded away.
    public var fresh: Int { rows.count(where: \.isNew) }
}

/// Where the arrow keys stop: a repository's heading, or a row.
public enum Stop: Hashable, Sendable {
    case repository(String)
    case row(Key)

    public var row: Key? { if case .row(let key) = self { key } else { nil } }

    /// What Space does with the cursor here.
    public enum Space: Equatable, Sendable {
        /// Folds or unfolds this repository, as a click on its heading.
        case fold(String)
        /// Opens or closes Reviewed.
        case reviewed
    }
}

/// On a repository's heading Space folds it. Anywhere else it opens or closes Reviewed, if there is a Reviewed.
public func spaceKey(at cursor: Stop?, hasReviewed: Bool) -> Stop.Space? {
    if case .repository(let name) = cursor { return .fold(name) }
    return hasReviewed ? .reviewed : nil
}

extension Board {
    /// What a tab lists, by repository. They stand in the order of their names, so news does not move them around.
    public func repositories(_ tab: Tab) -> [Repository] {
        var found: [String: Repository] = [:]
        for row in tab == .mine ? news : attention { found[row.id.repo, default: Repository(id: row.id.repo)].news.append(row) }
        for group in tab == .mine ? mine : review { found[group.id.repo, default: Repository(id: group.id.repo)].groups.append(group) }
        return found.values.sorted { ($0.id.lowercased(), $0.id) < ($1.id.lowercased(), $1.id) }
    }
}

extension [Repository] {
    /// Every heading, and the rows of those that are open.
    public func stops(folded: Set<String>) -> [Stop] {
        flatMap { repository in [.repository(repository.id)] + (folded.contains(repository.id) ? [] : repository.rows.map { .row($0.id) }) }
    }
}

extension [Stop] {
    /// What to select when the list opens: a row, or a heading when everything is folded.
    public var start: Stop? { first { $0.row != nil } ?? first }

    /// What to select when `gone` left the list: the next row that is still there, or else the last one before it.
    public func follower(of gone: Stop?, in old: [Stop]) -> Stop? {
        guard let gone, let at = old.firstIndex(of: gone) else { return start }
        let left = Set(filter { $0.row != nil })
        return old[at...].first(where: left.contains) ?? old[..<at].last(where: left.contains) ?? start
    }
}
