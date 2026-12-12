import Foundation
import LiteCore

let saved = Saved()
let checker = Checker(login: nil, snapshot: Snapshot())
let from = Date.now
let result = try await checker.check(floor: from.addingTimeInterval(-7 * 86400))
var memory = Memory()
memory.take(result.snapshot, now: .now)
let board = Board(result.snapshot, memory: memory, me: result.login)
print("attention", board.attention.count, "review", board.review.map(\.rows.count), "reviewed", board.reviewed.count, "seconds", Date.now.timeIntervalSince(from))
for row in board.attention { print(" ", row.reason!.text.split(separator: " ").dropFirst().joined(separator: " "), row.url.fragment ?? "-") }
let again = Date.now
_ = try await checker.check(floor: from.addingTimeInterval(-7 * 86400))
print("again", Date.now.timeIntervalSince(again), "low", result.isLow, "pulls", result.snapshot.pulls.mapValues(\.count).values.sorted(), "read", result.read.count)
