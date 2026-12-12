import Foundation

/// A PR's place in a stack of open PRs that build on each other.
public struct StackPlace: Hashable, Codable, Sendable {
    /// The number of the bottom PR.
    public var id: Int
    /// 1 at the bottom.
    public var position: Int
    public var size: Int
    /// The branch the stack merges into.
    public var base: String
}

/// Finds the stacks of a repo: a PR sits on the open PR whose branch it merges into. PRs that
/// stand alone are left out.
public func stackPlaces(_ pulls: [PullRef]) -> [Int: StackPlace] {
    var byHead: [String: PullRef] = [:]
    for pull in pulls { if let head = pull.head { byHead[head] = pull } }

    var found: [Int: (bottom: PullRef, position: Int)] = [:]
    for pull in pulls {
        var bottom = pull
        var visited: Set<Int> = [pull.number]
        while let below = byHead[bottom.base], visited.insert(below.number).inserted { bottom = below }
        // Branches that go in a circle have no bottom.
        if byHead[bottom.base] == nil { found[pull.number] = (bottom, visited.count) }
    }
    let sizes = Dictionary(grouping: found.values, by: \.bottom.number).mapValues(\.count)
    return found.compactMapValues { place in
        let size = sizes[place.bottom.number] ?? 1
        return size > 1 ? StackPlace(id: place.bottom.number, position: place.position, size: size, base: place.bottom.base) : nil
    }
}
