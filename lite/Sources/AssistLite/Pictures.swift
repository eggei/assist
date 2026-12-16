import AppKit
import LiteCore
import SwiftUI

/// Draws every state with made-up PRs into PNG files: `assist-lite --pictures folder`.
@MainActor
enum Pictures {
    private static let me = "octocat", now = Date.now, width = PanelView.width + 48

    static func write(to folder: URL) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        Motion.isStill = true
        // Opening a row saves the list. Keep the made-up one away from yours.
        let home = FileManager.default.temporaryDirectory.appending(path: "assist-lite-pictures-\(ProcessInfo.processInfo.processIdentifier)")
        setenv("ASSIST_LITE_HOME", home.path, 1)
        defer { try? FileManager.default.removeItem(at: home) }
        // Settings changed for a picture are not for the next one.
        defer { UserDefaults().removePersistentDomain(forName: "pictures") }
        func panel(_ name: String, dark: Bool = false, maxHeight: CGFloat = 1100, _ change: (AppModel) -> Void = { _ in }) throws {
            UserDefaults().removePersistentDomain(forName: "pictures")
            let model = sample()
            model.open()
            model.pretend()
            change(model)
            try draw(PanelView(model: model, maxHeight: maxHeight).padding(24), width: width, dark: dark, to: folder.appending(path: name + ".png"))
        }
        try panel("list")
        try panel("list-dark", dark: true)
        try panel("list-reviewed") { $0.toggleReviewed() }
        for dark in [false, true] {
            let end = dark ? "-dark" : ""
            try panel("list-folded" + end, dark: dark) { $0.toggle("acme/web"); $0.fold("acme/infra", true); $0.selected = .repository("acme/web") }
            try panel("mine-folded" + end, dark: dark) { $0.show(.mine); $0.toggle("acme/api") }
            try panel("list-keys" + end, dark: dark) { $0.selected = .row(Key("acme/web", 497)); $0.toggleKeys() }
            try panel("mine-keys" + end, dark: dark) { $0.show(.mine); $0.toggleKeys() }
        }
        try panel("list-keys-heading") { $0.selected = .repository("acme/api"); $0.toggleKeys() }
        try panel("list-keys-scrolls", maxHeight: 420) { $0.toggleKeys() }
        try panel("list-copied") { $0.pretend(hasCopied: true) }
        for dark in [false, true] {
            // Three in acme/web, the cursor on the last.
            try panel("list-selected" + (dark ? "-dark" : ""), dark: dark) {
                $0.pretend(selecting: [Key("acme/web", 497), Key("acme/web", 496), Key("acme/web", 495)])
                $0.selected = .row(Key("acme/web", 495))
            }
            // Snoozed, with the way back. The arrow keys moved the cursor, so it has a ring.
            try panel("list-undo" + (dark ? "-dark" : ""), dark: dark) { model in
                if let row = model.walk.first(where: { $0.id.number == 482 }) { model.run(.snooze, on: row) }
                model.pretend(keyedTo: .row(Key("acme/api", 490)))
            }
        }
        try panel("list-undo-many") { model in
            model.pretend(selecting: [Key("acme/api", 482), Key("acme/api", 490)])
            if let row = model.walk.first(where: { $0.id.number == 482 }) { model.run(.snooze, on: row) }
        }
        try panel("list-selected-refused") { $0.pretend(selecting: [Key("acme/api", 482)], refused: "Unselect acme/api first") }
        try panel("list-selected-scrolls", maxHeight: 420) { $0.pretend(selecting: [Key("acme/api", 482)]) }
        try panel("list-keys-copied") { $0.toggleKeys(); $0.pretend(hasCopied: true) }
        try panel("list-scrolls", maxHeight: 420)
        try panel("list-command") { $0.holdsCommand = true }
        try panel("mine") { $0.show(.mine) }
        try panel("mine-dark", dark: true) { $0.show(.mine) }
        try panel("mine-quiet") { model in
            model.visit = { _ in }
            for row in model.board.news { model.run(.open, on: row) }
            model.open()
            model.show(.mine)
        }
        func snooze(_ model: AppModel) {
            for number in [490, 482] { if let row = model.walk.first(where: { $0.id.number == number }) { model.run(.snooze, on: row) } }
            model.toggleReviewed()
        }
        try panel("list-snoozed", snooze)
        try panel("list-snoozed-dark", dark: true, snooze)
        for dark in [false, true] {
            let end = dark ? "-dark" : ""
            try panel("list-pinned" + end, dark: dark) { $0.togglePin() }
            try panel("list-short" + end, dark: dark, maxHeight: Spot.least) { $0.togglePin() }
        }
        try panel("list-pinned-keys") { $0.togglePin(); $0.toggleKeys() }
        try panel("list-short-keys", maxHeight: Spot.least) { $0.togglePin(); $0.toggleKeys() }
        try panel("list-pinned-command") { $0.togglePin(); $0.holdsCommand = true }
        try panel("settings-pinned") { $0.togglePin(); $0.page = .settings }
        try panel("chat-trouble") { $0.pretend(chatTrouble: "Ghostty didn’t open. Choose another terminal, or open Ghostty and try the chat again.") }
        try panel("list-refreshing") { $0.pretend(isChecking: true, checkedAt: now - 30) }
        try panel("offline") { $0.pretend(trouble: .offline, checkedAt: now - 250) }
        try panel("limited") { $0.pretend(trouble: .limited(until: now + 900), checkedAt: now - 130) }
        try panel("signed-out") { $0.pretend(trouble: .signedOut, checkedAt: nil) }
        try panel("no-cli") { $0.pretend(trouble: .noCLI, checkedAt: nil) }
        try panel("first-check") { $0.pretend(checkedAt: nil) }
        try panel("settings") { $0.page = .settings }
        try panel("settings-dark", dark: true) { $0.page = .settings }
        try panel("settings-recording") { $0.page = .settings; $0.pretend(recording: .waiting) }
        try panel("settings-refused") { $0.page = .settings; $0.pretend(recording: .refused("Apps use **⌘K** themselves. Add ⌃ or ⌥.")) }
        try panel("settings-scrolls", maxHeight: 600) { $0.page = .settings }
        try panel("settings-own-terminal") { $0.page = .settings; $0.use(.own) }
        try panel("settings-no-notch") { $0.page = .settings; $0.hasNotch = false }
        try panel("settings-every-5-minutes", maxHeight: 1200) { $0.page = .settings; $0.interval = .fiveMinutes }
        try panel("offline-every-5-minutes") { $0.interval = .fiveMinutes; $0.pretend(trouble: .offline, checkedAt: nil) }
        let empty = AppModel(saved: Saved(login: me, checkedAt: now), defaults: UserDefaults(suiteName: "pictures")!)
        try draw(PanelView(model: empty, maxHeight: 1000).padding(24), width: width, to: folder.appending(path: "empty.png"))
        empty.show(.mine)
        try draw(PanelView(model: empty, maxHeight: 1000).padding(24), width: width, to: folder.appending(path: "mine-empty.png"))
        empty.toggleKeys()
        try draw(PanelView(model: empty, maxHeight: 1000).padding(24), width: width, to: folder.appending(path: "mine-empty-keys.png"))
        try draw(indicators, width: 420, to: folder.appending(path: "indicator.png"))
    }

    private static var indicators: some View {
        // All end at the right edge of the notch.
        VStack(alignment: .trailing, spacing: 36) {
            let states: [(Dot, String?, Bool)] = [(.waiting, "9", false), (.waiting, "10", true), (.clear, nil, false), (.stale, "9", false), (.stale, nil, false), (.none, "!", false), (.none, nil, false)]
            ForEach(states.indices, id: \.self) { i in
                let (dot, mark, glows) = states[i]
                let size = CGSize(width: 186 + PillView.wing(mark), height: 32)
                PillView(dot: dot, mark: mark, height: 32).padding(.trailing, 186)
                    .background(.black, in: UnevenRoundedRectangle(bottomLeadingRadius: 10, bottomTrailingRadius: 10))
                    .background(alignment: .top) { if glows, let light = Light(size).image(at: 5) { Image(decorative: light, scale: 1).interpolation(.high) } }
            }
        }
        .padding(60)
    }

    private static func draw(_ view: some View, width: CGFloat, dark: Bool = false, to file: URL) throws {
        let wall = dark ? Color(hex: 0x22303b) : Color(hex: 0xb7ccd9)
        let host = NSHostingView(rootView: view.frame(width: width).background(wall))
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        // The list measures itself, so give it a few rounds.
        for _ in 0..<4 {
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: .now + 0.05)
            window.setContentSize(host.fittingSize)
        }
        guard let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return }
        host.cacheDisplay(in: host.bounds, to: bitmap)
        try bitmap.representation(using: .png, properties: [:])?.write(to: file)
    }

    private static func sample() -> AppModel {
        var snapshot = Snapshot(), memory = Memory()
        memory.take(Snapshot(), now: now - 86400)
        func add(_ repo: String, _ number: Int, _ title: String, by author: String, at minutes: Double, verdict: Verdict? = nil) -> Key {
            let key = Key("acme/\(repo)", number), at = now - minutes * 60
            snapshot.subjects[key] = Subject(
                key: key, title: title, author: Person(author), url: URL(string: "https://github.com/acme/\(repo)/pull/\(number)")!, createdAt: at, updatedAt: at)
            snapshot.details[key] = Details(readFor: at, myReviews: verdict.map { [MyReview($0, at: now - 80000 - minutes * 60)] } ?? [])
            if verdict != nil { snapshot.reviewed.insert(key) }
            return key
        }
        func note(_ key: Key, by who: String, at minutes: Double, mentionsMe: Bool) {
            let url = snapshot.subjects[key]!.url
            snapshot.details[key]?.notes.append(Note(id: "c1", author: Person(who), at: now - minutes * 60, url: url, mentionsMe: mentionsMe))
        }
        let again = add("api", 482, "Retry webhook deliveries with backoff", by: "priya", at: 5, verdict: .changesRequested)
        note(add("web", 471, "Cache session lookups", by: "tomas", at: 10, verdict: .approved), by: "tomas", at: 10, mentionsMe: false)
        note(add("infra", 468, "Postgres 17 upgrade plan", by: "dana", at: 20, verdict: .commented), by: "dana", at: 20, mentionsMe: true)
        snapshot.requested = [
            again, add("web", 497, "Add an export button to invoices", by: "lena", at: 30), add("web", 496, "Stream CSV rows from the API", by: "lena", at: 31),
            add("web", 495, "Add the export job table", by: "lena", at: 32), add("web", 512, "Show seat usage on the billing page", by: "omar", at: 40),
            add("web", 510, "Count active seats per day", by: "omar", at: 41), add("api", 490, "Fix the flaky date test in CI, which only fails on the last day of a month", by: "kofi", at: 50),
            add("api", 498, "Page the audit log", by: "nadia", at: 51),
        ]
        _ = add("api", 481, "Split the webhook worker", by: "priya", at: 100, verdict: .approved)
        _ = add("web", 465, "Drop the legacy invoice view", by: "nadia", at: 110, verdict: .changesRequested)
        _ = add("infra", 459, "Document the on-call rotation", by: "dana", at: 120, verdict: .commented)
        func chain(_ numbers: ClosedRange<Int>, _ stack: Int?) -> [PullRef] {
            numbers.map { PullRef($0, base: $0 == numbers.lowerBound ? "main" : "b\($0 - 1)", head: "b\($0)", stack: stack) }
        }
        snapshot.pulls = ["acme/web": chain(495...497, 499) + chain(509...513, 514), "acme/api": chain(498...499, nil)]
        memory.take(snapshot, now: now - 60)
        // Everything asked of you is opened already, except one.
        for row in Board(snapshot, memory: memory, me: me).review.flatMap(\.rows) where row.id.number != 490 { memory.open(row, in: snapshot) }
        func own(_ repo: String, _ number: Int, _ title: String, at minutes: Double, _ state: PullState, _ reviews: (String, Verdict)...) {
            let key = add(repo, number, title, by: me, at: minutes)
            snapshot.mine.insert(key)
            snapshot.states[key] = state
            for (i, (who, verdict)) in reviews.enumerated() {
                snapshot.details[key]!.reviews.append(Review(id: "r\(i)", author: Person(who), verdict: verdict, at: now - minutes * 60, url: snapshot.subjects[key]!.url))
            }
        }
        own("web", 521, "Validate addresses at checkout", at: 5, PullState(head: "a", merge: .ready), ("lena", .approved))
        own("api", 514, "Batch the nightly exports", at: 20, PullState(head: "a", merge: .blocked), ("tomas", .changesRequested))
        own("api", 508, "Store invoices as PDF", at: 30, PullState(head: "a", asked: ["priya", "omar"], merge: .blocked), ("priya", .commented))
        own("web", 530, "Rename the address fields", at: 400, PullState(head: "a", asked: ["sam"], merge: .blocked, checks: .failed))
        own("web", 527, "Show the address book in settings", at: 300, PullState(head: "a", asked: ["omar"], merge: .blocked))
        own("web", 526, "Edit and delete saved addresses", at: 301, PullState(head: "a", asked: ["omar"], merge: .blocked))
        own("web", 525, "Add a table for saved addresses", at: 302, PullState(head: "a", merge: .blocked), ("lena", .approved))
        own("api", 503, "Cache exchange rates for an hour", at: 310, PullState(head: "a", asked: ["sam"], merge: .blocked))
        own("web", 498, "Try the new date picker", at: 320, PullState(isDraft: true, head: "a"))
        snapshot.pulls["acme/web"]! += chain(525...527, 528)
        memory.take(snapshot, now: now - 50)
        memory.chats[Key("acme/web", 496)] = Chat(startedAt: now - 3600, session: UUID(), folder: NSHomeDirectory())
        let defaults = UserDefaults(suiteName: "pictures")!
        return AppModel(saved: Saved(login: me, snapshot: snapshot, memory: memory, checkedAt: now), defaults: defaults)
    }
}
