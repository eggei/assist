import Accessibility
import AppKit
import LiteCore
import Network
import Observation
import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers

/// What the list asks of its window.
@MainActor
protocol ListWindow: AnyObject {
    /// Top left.
    var corner: CGPoint { get }
    func focus()
    /// The mouse moved, with its button down.
    func drag()
    func drop()
    /// The list is about to change its height, and shows it as a movement.
    func makeRoom()
}

/// Everything the windows show, and everything you can do.
@MainActor @Observable
final class AppModel {
    enum Page { case list, settings }
    typealias Tab = LiteCore.Tab
    enum Recording: Equatable { case off, waiting, refused(String) }

    private(set) var board = Board()
    private(set) var login: String?
    private(set) var checkedAt: Date?
    private(set) var trouble: Trouble?
    private(set) var isChecking = false
    /// Light at the notch: something new arrived and you have not looked yet.
    private(set) var isGlowing = false
    private(set) var isOpen = false
    /// The list stays open until you click its x.
    private(set) var isPinned: Bool
    var page = Page.list
    private(set) var tab: Tab { didSet { saved.memory.tab = tab } }
    /// The repositories that are folded, on each tab.
    private var folded: [Tab: Set<String>] { didSet { saved.memory.folded = folded } }
    var selected: Stop?
    /// The keys of Refresh and Settings show while ⌘ is held.
    var holdsCommand = false
    var showsReviewed = false
    /// The footer lists every key.
    private(set) var showsKeys = false
    /// The PRs selected to act on together. `selected` is the cursor.
    private(set) var selection = Selection()
    /// For a moment in the footer: "Link copied", or why a row could not be selected.
    private(set) var footnote: Footnote?
    /// Snooze and Clear take a PR out of sight with one key, so the footer offers the way back for a moment.
    private(set) var offer: Offer?
    /// The keyboard moved the cursor last, so it has a ring. The mouse shows where it is itself.
    private(set) var isByKey = false
    /// Set when the arrow keys move the selection, so the list can scroll to it.
    private(set) var reveal: Stop?
    private(set) var recording = Recording.off
    private(set) var opensAtLogin = false
    private(set) var loginNeedsApproval = false
    var hasNotch = true

    var atNotch: Bool { didSet { defaults.set(atNotch, forKey: "atNotch"); if !atNotch { isGlowing = false } } }
    var glows: Bool { didSet { defaults.set(glows, forKey: "glows"); if !glows { isGlowing = false } } }
    private(set) var shortcut: Shortcut
    var chatCommand: String { didSet { defaults.set(chatCommand, forKey: "chatCommand") } }
    private(set) var terminal: TerminalChoice { didSet { defaults.set(terminal.saved, forKey: "terminal") } }
    var ownTerminal: String { didSet { defaults.set(ownTerminal, forKey: "ownTerminal") } }
    var nap: Nap { didSet { defaults.set(nap.rawValue, forKey: "nap") } }
    var interval: Interval {
        didSet {
            defaults.set(interval.rawValue, forKey: "interval")
            // At once, not after the old wait: from the last check, or now if that is past.
            if trouble == nil, !isChecking, !isAsleep, let checkedAt { wait(until: checkedAt.addingTimeInterval(interval.delay(isLow: isLow))) }
        }
    }
    /// Why the last chat did not open.
    private(set) var chatTrouble: String?
    /// The chats whose window is still open.
    private var openChats: Set<Key> = []

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var saved: Saved
    @ObservationIgnored private var checker: Checker
    @ObservationIgnored private var next: Task<Void, Never>?
    @ObservationIgnored private var glowEnd: Task<Void, Never>?
    @ObservationIgnored private var footnoteEnd: Task<Void, Never>?
    @ObservationIgnored private var offerEnd: Task<Void, Never>?
    /// What the list moves with right now, for the heights it only learns after a change. Nil when they jump.
    @ObservationIgnored private(set) var motion: Motion.Change?
    @ObservationIgnored private var isTryingGlow = false
    @ObservationIgnored private var isAsleep = false
    /// Few of GitHub's requests were left at the last check.
    @ObservationIgnored private var isLow = false
    @ObservationIgnored private var wroteAt = Date.distantPast
    /// After Tab, Space and Enter belong to the focused button.
    @ObservationIgnored private var isTabbing = false
    /// What was selected on the other tab.
    @ObservationIgnored private var other: Stop?
    /// The list has the keys, so you are looking at it.
    @ObservationIgnored private var isFocused = false
    /// How tall the list is, with its header and footer.
    @ObservationIgnored var height: CGFloat = 0
    /// Where the list was put, as the top left corner. Nil under the notch.
    @ObservationIgnored var corner: CGPoint?
    @ObservationIgnored weak var window: (any ListWindow)?
    @ObservationIgnored private let network = NWPathMonitor()
    /// Registers the shortcut, or nothing while new keys are recorded.
    @ObservationIgnored var useShortcut: (Shortcut?) -> Bool = { _ in true }
    @ObservationIgnored var visit: (URL) -> Void = { NSWorkspace.shared.open($0) }

    init(saved: Saved = .load(), defaults: UserDefaults = .standard) {
        self.saved = saved
        self.defaults = defaults
        atNotch = defaults.object(forKey: "atNotch") as? Bool ?? true
        glows = defaults.object(forKey: "glows") as? Bool ?? true
        shortcut = defaults.data(forKey: "shortcut").flatMap { try? JSONDecoder().decode(Shortcut.self, from: $0) } ?? .standard
        chatCommand = defaults.string(forKey: "chatCommand") ?? ChatCommand.standard
        terminal = TerminalChoice(defaults.string(forKey: "terminal"))
        ownTerminal = defaults.string(forKey: "ownTerminal") ?? ""
        nap = Nap(rawValue: defaults.integer(forKey: "nap")) ?? .day
        interval = Interval(rawValue: defaults.integer(forKey: "interval")) ?? .standard
        checker = Checker(login: saved.login, snapshot: saved.snapshot)
        login = saved.login
        checkedAt = saved.checkedAt
        (tab, folded) = (saved.memory.tab, saved.memory.folded)
        (isPinned, corner) = (saved.memory.pinnedAt != nil, saved.memory.pinnedAt)
        if let login { board = Board(saved.snapshot, memory: saved.memory, me: login) }
    }

    // MARK: What the windows ask

    var isFirstCheck: Bool { checkedAt == nil && !isSignedOut }
    var isSignedOut: Bool { trouble == .signedOut || trouble == .noCLI }
    /// The list is old: GitHub cannot be reached or asks to wait.
    var isStale: Bool { trouble != nil && !isSignedOut }
    var usesNotch: Bool { atNotch && hasNotch }
    /// What the arrow keys walk, from top to bottom.
    var stops: [Stop] {
        guard !isSignedOut, !isFirstCheck else { return [] }
        return board.repositories(tab).stops(folded: folded[tab] ?? []) + (tab == .reviews && showsReviewed ? board.reviewed.map { .row($0.id) } : [])
    }
    /// The rows among them.
    var walk: [Row] {
        let rows = Dictionary(board.rows.map { ($0.id, $0) }) { first, _ in first }
        return stops.compactMap { $0.row.flatMap { rows[$0] } }
    }
    var selectedRow: Row? { walk.first { $0.id == selected?.row } }
    func isFolded(_ repository: String) -> Bool { folded[tab]?.contains(repository) == true }
    var summary: String {
        if trouble == .noCLI { return "assist lite: GitHub CLI is missing" }
        if isSignedOut { return "assist lite: GitHub CLI is signed out" }
        let parts = [
            board.waiting.isEmpty ? nil : "\(board.waiting.count) waiting on you", board.news.isEmpty ? nil : "\(board.news.count) of your PRs with news",
        ].compactMap { $0 }
        return parts.isEmpty ? "Nothing waiting on you" : parts.joined(separator: ", ")
    }

    // MARK: Motion

    /// Makes a change that shows on the screen as a movement.
    private func move(waits: Bool = false, _ change: () -> Void) {
        guard !Motion.isOff else { return change() }
        let new = Motion.Change(delay: waits ? Motion.wait : 0)
        motion = new
        window?.makeRoom()
        DispatchQueue.main.asyncAfter(deadline: .now() + new.lasts) { [weak self] in if self?.motion === new { self?.motion = nil } }
        var transaction = Transaction(animation: new.animation)
        transaction.waits = waits
        withTransaction(transaction, change)
    }

    /// Goes to Settings, or back to the list.
    func turn(to new: Page) { move { page = new } }

    // MARK: Checking

    func start() {
        let center = NSWorkspace.shared.notificationCenter
        for (name, sleeps) in [(NSWorkspace.screensDidSleepNotification, true), (NSWorkspace.screensDidWakeNotification, false), (NSWorkspace.willSleepNotification, true), (NSWorkspace.didWakeNotification, false)] {
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.sleep(sleeps) }
            }
        }
        network.pathUpdateHandler = { [weak self] path in
            let isOnline = path.status == .satisfied
            Task { @MainActor in
                // Only when something went wrong: every change of network would be too many checks.
                if isOnline, self?.trouble == .offline { self?.refresh() }
            }
        }
        network.start(queue: .global(qos: .utility))
        refresh()
    }

    private func sleep(_ sleeps: Bool) {
        guard sleeps != isAsleep else { return }
        isAsleep = sleeps
        if sleeps { next?.cancel() } else { refresh() }
    }

    func refresh() {
        guard !isChecking else { return }
        // Asking again before the limit ends only makes it longer.
        if case .limited(let until) = trouble, until > .now { return wait(until: until) }
        next?.cancel()
        isChecking = true
        Task {
            var delay = interval.delay(isLow: isLow)
            do {
                let result = try await checker.check(floor: saved.memory.floor(now: .now))
                take(result)
                isLow = result.isLow
                delay = interval.delay(isLow: isLow)
            } catch let found as Trouble {
                // One failed check is no news. Try again soon before saying so.
                switch found {
                case .offline, .failed:
                    if interval.isRecent(checkedAt, now: .now) { delay = 10 } else { trouble = found }
                case .limited(let until):
                    trouble = found
                    delay = max(5, until.timeIntervalSinceNow)
                case .noCLI, .signedOut:
                    trouble = found
                    isGlowing = false
                }
            } catch {}
            isChecking = false
            // A snooze also ends while GitHub cannot be reached.
            if login != nil, saved.memory.wake(now: .now) { show() }
            if !isAsleep { wait(until: .now.addingTimeInterval(delay)) }
        }
    }

    private func wait(until time: Date) {
        next?.cancel()
        next = Task { [weak self] in
            try? await Task.sleep(for: .seconds(max(1, time.timeIntervalSinceNow)))
            if !Task.isCancelled { self?.refresh() }
        }
    }

    func take(_ result: Checker.Result) {
        if saved.login != nil, saved.login != result.login {
            saved = Saved()
            // How you left the list has nothing to do with the account.
            (saved.memory.tab, saved.memory.folded) = (tab, folded)
        }
        saved.login = result.login
        saved.snapshot = result.snapshot
        saved.memory.take(result.snapshot, now: .now)
        for (key, at) in result.read { saved.memory.acknowledge(key, upTo: at) }
        saved.checkedAt = .now
        login = result.login
        let hadList = checkedAt != nil && trouble == nil
        checkedAt = .now
        trouble = nil
        show(moves: hadList)
        // The list hardly changes, so do not write it at every check.
        if Date.now.timeIntervalSince(wroteAt) > 600 { write() }
    }

    /// Sorts the list again after a check or a click. `then` is part of the same change: a row that comes in does not see a cursor that moves right after it.
    private func show(moves: Bool = true, then: () -> Void = {}) {
        let before = stops, old = board, new = Board(saved.snapshot, memory: saved.memory, me: login ?? "")
        // A row that goes to another place leaves the old one too.
        let left = old.repositories(tab).stops(folded: []), stay = new.repositories(tab).stops(folded: [])
        func change() {
            board = new
            let after = stops
            // The selected row moved away: take the one that slid into its place.
            if selected.map(after.contains) != true { selected = after.follower(of: selected, in: before) }
            keepSelection()
            then()
        }
        if moves { move(waits: left.filter(stay.contains) != stay.filter(left.contains) || !Set(left).isSubset(of: stay), change) } else { change() }
        if !saved.memory.announce(board).isEmpty { glow() }
        if !isTryingGlow, board.news.isEmpty, !board.waiting.contains(where: \.isNew) { isGlowing = false }
        if old.waiting.map(\.signature) != board.waiting.map(\.signature) || old.news.map(\.signature) != board.news.map(\.signature) || old.reviewed.map(\.id) != board.reviewed.map(\.id) { write() }
    }

    func write() {
        wroteAt = .now
        saved.memory.pinnedAt = isPinned ? corner : nil
        saved.write()
    }

    private func glow() {
        guard glows, usesNotch else { return }
        isGlowing = true
        isTryingGlow = false
        glowEnd?.cancel()
        // You are looking at the list already, so a moment is enough. A pinned one can be open without you.
        if isFocused { endGlowSoon() }
    }

    /// The button in Settings: the same light for a moment, with nothing new and also when the glow is off.
    func tryGlow() {
        guard usesNotch else { return }
        isGlowing = true
        isTryingGlow = true
        endGlowSoon()
    }

    private func endGlowSoon() {
        glowEnd?.cancel()
        glowEnd = Task { [weak self] in
            try? await Task.sleep(for: .seconds(7))
            guard !Task.isCancelled, let self else { return }
            isGlowing = false
            isTryingGlow = false
        }
    }

    // MARK: The list

    func open() {
        guard !isOpen else { window?.focus(); return }
        page = .list
        showsReviewed = false
        showsKeys = false
        footnote = nil
        selection.clear()
        selected = stops.start
        isByKey = false
        other = nil
        isOpen = true
        catchUp()
    }

    /// Closes the list, or only leaves it if it is pinned.
    func close() {
        if recording != .off { stopRecording() }
        chatTrouble = nil
        holdsCommand = false
        guard !isPinned else { return }
        isOpen = false
        corner = nil
        selection.clear()
    }

    /// A pinned list only comes to the front.
    func toggle() { isOpen && !isPinned ? close() : open() }

    func togglePin() {
        if !isPinned, corner == nil { corner = window?.corner }
        isPinned.toggle()
        write()
    }

    /// The x of a pinned list, the only thing that closes it.
    func unpinAndClose() {
        togglePin()
        close()
    }

    func look() {
        isFocused = true
        // A pinned list was open before.
        catchUp()
    }

    /// The keys went to another window.
    func lookAway() {
        isFocused = false
        close()
    }

    /// What can have changed while you did not look, and the glow, which has done its work.
    private func catchUp() {
        isTabbing = false
        findOpenChats()
        readLoginItem()
        isGlowing = false
        isTryingGlow = false
        glowEnd?.cancel()
    }

    private func open(_ row: Row) {
        withdrawOffer()
        visit(row.url)
        close()
        saved.memory.open(row, in: saved.snapshot)
        show()
        write()
    }

    // MARK: What you can do with a row

    func actions(on row: Row) -> [RowAction] { row.actions(on: tab, canResume: canResume(row.id)) }

    /// The selected rows, in the order of the list.
    var selectedRows: [Row] { walk.filter { selection.contains($0.id) } }

    /// What the menu of a row offers: for all selected rows when it is one of several.
    func menuActions(on row: Row) -> [RowAction] { selection.actions(for: row, among: selectedRows + [row], on: tab, canResume: canResume(row.id)) }

    /// The rows a key or the menu of `row` acts on.
    func rows(for row: Row, always: Bool = false) -> [Row] {
        let keys = selection.rows(for: row.id, always: always)
        return keys == [row.id] ? [row] : selectedRows.filter { keys.contains($0.id) }
    }

    /// A key or a menu: on all selected rows when `row` is one of several, otherwise on it alone.
    func act(_ action: RowAction, on row: Row, always: Bool = false) {
        switch action {
        case .select: return select(row.id, true)
        case .unselect: return select(row.id, false)
        case .unselectAll: return unselectAll()
        default: break
        }
        let rows = rows(for: row, always: always)
        if rows.count > 1 { run(action, on: rows) } else { run(action, on: rows.first ?? row) }
    }

    /// A menu can hold a row that has left the list meanwhile. The action is still about that PR.
    func run(_ action: RowAction, on row: Row) {
        let rows = walk, at = rows.firstIndex { $0.id == row.id }
        let next = at.flatMap { i in i + 1 < rows.count ? rows[i + 1] : i > 0 ? rows[i - 1] : nil }, before = saved.memory, place = place
        switch action {
        case .open: return open(row)
        case .chat, .resume: return chat(about: row)
        case .copyLink: return copyLinks(of: [row])
        case .openStack(let number): return openStack(number, of: row.id)
        case .snooze:
            saved.memory.snooze(row.id, for: nap, now: .now)
            offer(Undo(nap.done(1), of: [row.id], from: before, to: saved.memory), at: place)
        case .wake:
            withdrawOffer()
            saved.memory.unsnooze(row.id)
            // It is back because you said so, so nothing glows for it.
            _ = saved.memory.announce(Board(saved.snapshot, memory: saved.memory, me: login ?? ""))
        case .clear:
            saved.memory.open(row, in: saved.snapshot)
            offer(Undo(clearedText(1, ofSelection: false), of: [row.id], from: before, to: saved.memory), at: place)
        case .select, .unselect, .unselectAll: return act(action, on: row)
        }
        show {
            // A review request only loses its dot. Anything else has moved, so go on with the next row.
            if let next, action != .clear || board.row(row.id)?.reason != row.reason, walk.contains(where: { $0.id == next.id }) { selected = .row(next.id) }
        }
        reveal = selected
        write()
    }

    /// The same on several rows of one repository. Afterwards nothing is selected, unless the links were only copied.
    private func run(_ action: RowAction, on rows: [Row]) {
        let before = saved.memory, place = place
        switch action {
        case .copyLink: return copyLinks(of: rows)
        case .openStack(let number): return openStack(number, of: rows[0].id)
        case .chat, .resume: chat(about: rows)
        case .open:
            withdrawOffer()
            for row in rows {
                visit(row.url)
                saved.memory.open(row, in: saved.snapshot)
            }
            close()
        case .snooze:
            let rows = rows.filter { $0.snooze == nil }
            for row in rows { saved.memory.snooze(row.id, for: nap, now: .now) }
            offer(Undo(nap.done(rows.count), of: rows.map(\.id), from: before, to: saved.memory), at: place)
        case .wake:
            withdrawOffer()
            for row in rows { saved.memory.unsnooze(row.id) }
            _ = saved.memory.announce(Board(saved.snapshot, memory: saved.memory, me: login ?? ""))
        case .clear:
            let rows = rows.filter(\.isClearable)
            for row in rows { saved.memory.open(row, in: saved.snapshot) }
            offer(Undo(clearedText(rows.count, ofSelection: true), of: rows.map(\.id), from: before, to: saved.memory), at: place)
        case .select, .unselect, .unselectAll: return
        }
        // The bar under the list leaves with the rows.
        move(waits: true) { selection.clear() }
        show()
        reveal = selected
        write()
    }

    // MARK: Undo

    /// Where you were in the list.
    struct Place {
        fileprivate var tab: Tab
        fileprivate var cursor: Stop?
        fileprivate var selection: Selection
    }

    /// What ⌘Z takes back, and where you were.
    struct Offer {
        var undo: Undo
        fileprivate var place: Place
    }

    private var place: Place { Place(tab: tab, cursor: selected, selection: selection) }

    private func offer(_ undo: Undo, at place: Place) {
        AccessibilityNotification.Announcement(undo.text).post()
        withAnimation(Motion.isOff ? nil : Motion.light) {
            footnote = nil
            offer = Offer(undo: undo, place: place)
        }
        offerEnd?.cancel()
        offerEnd = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Undo.lasts))
            if !Task.isCancelled { self?.withdrawOffer() }
        }
    }

    /// The time is up, or you went on with something else.
    private func withdrawOffer() {
        offerEnd?.cancel()
        guard offer != nil else { return }
        withAnimation(Motion.isOff ? nil : Motion.light) { offer = nil }
    }

    /// Takes back the last Snooze or Clear: the PRs, the cursor and what was selected.
    func undo() {
        guard let offer else { return }
        withdrawOffer()
        offer.undo.putBack(in: &saved.memory)
        // It is no news: you have seen it.
        _ = saved.memory.announce(Board(saved.snapshot, memory: saved.memory, me: login ?? ""))
        show(offer.place.tab)
        show {
            selection = offer.place.selection
            keepSelection()
            if let cursor = offer.place.cursor, stops.contains(cursor) { selected = cursor }
        }
        reveal = selected
        AccessibilityNotification.Announcement("Undone. Everything is back as it was.").post()
        write()
    }

    // MARK: Selecting several rows

    /// ⌘→ and ⌘←, or Select and Unselect in the menu.
    func select(_ key: Key, _ on: Bool) {
        if !on { return pick { $0.remove(key) } }
        if !pick({ $0.add(key) }) { refuseSelection() }
    }

    /// Checks, lights and the bar under the list come and go. The rows stay where they are.
    @discardableResult
    private func pick<Result>(_ change: (inout Selection) -> Result) -> Result {
        var new = selection
        let result = change(&new)
        if new != selection { move(waits: new.isEmpty) { selection = new } }
        return result
    }

    /// A click opens the row. With ⌘ it selects the row or unselects it, with ⇧ it selects the rows up to it.
    func click(_ row: Row) {
        switch NSApp.currentEvent?.modifierFlags.intersection(Shortcut.modifiers) ?? [] {
        case .command: toggleSelection(row.id)
        case .shift: extendSelection(to: row.id)
        default: run(.open, on: row)
        }
    }

    /// ⌘-click.
    func toggleSelection(_ key: Key) {
        selected = .row(key)
        if !pick({ $0.toggle(key) }) { refuseSelection() }
    }

    /// ⇧↑ ⇧↓, from the cursor to the next row of its repository.
    private func extendSelection(_ step: Int) {
        guard let key = selected?.row, let block = block(of: key) else { return }
        guard let to = pick({ $0.extend(from: key, by: step, in: block) }) else { return refuseSelection() }
        selected = .row(to)
        isByKey = true
        reveal = selected
    }

    /// ⇧-click, from the cursor or from where the range started.
    func extendSelection(to key: Key) {
        guard let block = block(of: key) else { return }
        let from = selected?.row
        if !pick({ $0.extend(from: from, to: key, in: block) }) { return refuseSelection() }
        selected = .row(key)
    }

    func unselectAll() { pick { $0.clear() } }

    private func refuseSelection() {
        NSSound.beep()
        if let refusal = selection.refusal { say(refusal) }
    }

    /// The rows next to `key` in its repository, that ⇧↑ ⇧↓ go through.
    private func block(of key: Key) -> [Key]? {
        let reviewed = tab == .reviews && showsReviewed ? board.reviewed : []
        return selectionBlocks(board.repositories(tab), folded: folded[tab] ?? [], reviewed: reviewed).first { $0.contains(key) }
    }

    private func keepSelection() { selection.keep(Set(walk.map(\.id))) }

    private func canResume(_ key: Key) -> Bool {
        openChats.contains(key) || ChatCommand(chatCommand).resumes && known(key) != nil
    }

    /// The chat Claude Code can go on with.
    private func known(_ key: Key) -> Chat? {
        saved.memory.chats[key].flatMap { $0.session != nil && $0.folder.map(FileManager.default.fileExists(atPath:)) == true ? $0 : nil }
    }

    private func findOpenChats() { openChats = Set(saved.memory.chats.keys.filter(Terminal.isOpen)) }

    /// Brings the PR's chat to the front, goes on with it, or starts one.
    private func chat(about row: Row) {
        let key = row.id, command = ChatCommand(chatCommand), tab = tab
        let old = command.resumes ? known(key) : nil, prompt = chatPrompt(row.subject.url, stack: saved.snapshot.stack(of: key))
        withdrawOffer()
        close()
        Task {
            if await Terminal.show(key, else: terminal) { return }
            var folder = old?.folder
            if folder == nil { folder = await Checkout.find(key.repo, chosen: saved.memory.folders[key.repo]) }
            if folder == nil {
                folder = await Checkout.ask(key.repo)
                saved.memory.folders[key.repo] = folder
            }
            guard let folder else { return comeBack(to: key, on: tab) }
            let chat = Chat(startedAt: .now, session: command.resumes ? old?.session ?? UUID() : nil, folder: folder)
            do {
                try await Terminal.start([key], command.lines(prompt, chat: chat, isAgain: old != nil), folder: folder, in: terminal, own: ownTerminal)
                saved.memory.chats[key] = chat
                findOpenChats()
                write()
            } catch {
                comeBack(to: key, on: tab)
                chatTrouble = (error as? Terminal.Failure)?.text ?? "The chat didn’t open. Choose another terminal, or try again."
            }
        }
    }

    /// One new chat with the links of several PRs, in the checkout of their repository. It is never resumed, so it is not kept.
    private func chat(about rows: [Row]) {
        let repo = rows[0].id.repo, keys = rows.map(\.id), tab = tab, command = ChatCommand(chatCommand)
        let lines = command.lines(chatPrompt(rows.map(\.subject.url)), chat: nil, isAgain: false)
        withdrawOffer()
        close()
        Task {
            var folder = await Checkout.find(repo, chosen: saved.memory.folders[repo])
            if folder == nil {
                folder = await Checkout.ask(repo)
                saved.memory.folders[repo] = folder
            }
            guard let folder else { return comeBack(to: keys[0], on: tab) }
            do {
                try await Terminal.start(keys, lines, title: chatTitle(count: keys.count, repo: repo), folder: folder, in: terminal, own: ownTerminal)
            } catch {
                comeBack(to: keys[0], on: tab)
                chatTrouble = (error as? Terminal.Failure)?.text ?? "The chat didn’t open. Choose another terminal, or try again."
            }
        }
    }

    private func comeBack(to key: Key, on tab: Tab) {
        open()
        show(tab)
        if stops.contains(.row(key)) { selected = .row(key) }
    }

    func use(_ terminal: TerminalChoice) { self.terminal = terminal }

    /// Any app, for a terminal that does not say it runs scripts. The list makes room for the dialog and comes back after it.
    func chooseTerminal() {
        close()
        let dialog = NSOpenPanel()
        dialog.directoryURL = .applicationDirectory
        dialog.allowedContentTypes = [.application]
        dialog.prompt = "Choose"
        // Over a pinned list.
        dialog.level = .modalPanel
        NSApp.activate()
        dialog.begin { [weak self] answer in
            MainActor.assumeIsolated {
                if answer == .OK, let app = dialog.url { self?.terminal = .app(app) }
                self?.open()
                self?.page = .settings
            }
        }
    }

    /// Goes to a tab, where what you had selected still is.
    func show(_ new: Tab) {
        if page != .list { turn(to: .list) }
        guard new != tab else { return }
        // The other list is just there.
        motion = nil
        selection.clear()
        (tab, selected, other) = (new, other, selected)
        if selected.map(stops.contains) != true { selected = stops.start }
        reveal = selected
        write()
    }

    /// Folds a repository or opens it, on this tab only. It stays like that the next time.
    func fold(_ repository: String, _ folds: Bool) {
        guard folds != isFolded(repository) else { return }
        move(waits: folds) {
            // Whatever was selected in it is hidden now.
            if folds { selected = .repository(repository) }
            if folds { folded[tab, default: []].insert(repository) } else { folded[tab]?.remove(repository) }
            keepSelection()
        }
        reveal = selected
        write()
    }

    /// A click on a heading, or Enter.
    func toggle(_ repository: String) {
        selected = .repository(repository)
        fold(repository, !isFolded(repository))
    }

    /// Opens the page of a stack on GitHub. It takes in no news: you have not seen any PR of it yet.
    func openStack(_ number: Int, of key: Key) {
        guard let url = key.stackURL(number) else { return }
        withdrawOffer()
        visit(url)
        close()
    }

    func toggleKeys() { showsKeys.toggle() }

    /// Puts the links of PRs on the clipboard, one per line, and says so for a moment.
    private func copyLinks(of rows: [Row]) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(rows.map(\.subject.url.absoluteString).joined(separator: "\n"), forType: .string)
        withdrawOffer()
        say(rows.count == 1 ? "Link copied" : "\(rows.count) links copied", isDone: true)
    }

    /// In the footer for a moment, and for VoiceOver.
    private func say(_ text: String, isDone: Bool = false) {
        AccessibilityNotification.Announcement(text).post()
        withAnimation(Motion.isOff ? nil : Motion.light) { footnote = Footnote(text: text, isDone: isDone) }
        footnoteEnd?.cancel()
        footnoteEnd = Task { [weak self] in
            try? await Task.sleep(for: .seconds(isDone ? 2 : 4))
            if !Task.isCancelled { withAnimation(Motion.isOff ? nil : Motion.light) { self?.footnote = nil } }
        }
    }

    func toggleReviewed() {
        move(waits: showsReviewed) {
            showsReviewed.toggle()
            if showsReviewed { selected = board.reviewed.first.map { .row($0.id) } } else if selected.map(stops.contains) != true { selected = stops.last }
            keepSelection()
        }
        reveal = selected
    }

    /// The pointer is over a row or a heading.
    func point(at stop: Stop) {
        if selected != stop { selected = stop }
        if isByKey { isByKey = false }
    }

    private func move(_ step: Int) {
        let all = stops
        guard !all.isEmpty else { return }
        let at = all.firstIndex { $0 == selected }
        selected = all[at.map { min(max($0 + step, 0), all.count - 1) } ?? 0]
        isByKey = true
        reveal = selected
    }

    /// The repository whose heading is the cursor. Space, ← and → fold it; on a row ← and → do nothing.
    var selectedHeading: String? { if case .repository(let name) = selected { name } else { nil } }

    /// True when the list used the key.
    func press(_ event: NSEvent) -> Bool {
        if recording != .off { return record(event) }
        let flags = event.modifierFlags.intersection(Shortcut.modifiers)
        let letter = event.charactersIgnoringModifiers?.lowercased() ?? ""
        let row = page == .list ? selectedRow : nil
        if flags == .command {
            switch event.keyCode {
            case 36 where page == .list, 76 where page == .list:
                if let row = row ?? selectedRows.first { act(.chat, on: row, always: true) }
                return true
            case 51 where page == .list:
                if tab == .reviews, let row { act(menuActions(on: row).contains(.wake) ? .wake : .snooze, on: row) }
                return true
            case 123 where page == .list, 124 where page == .list:
                if let row { select(row.id, event.keyCode == 124) }
                return true
            default: break
            }
            // The text fields in Settings. Without a menu bar, nothing else handles these.
            if page == .settings, let edit = ["x": #selector(NSText.cut(_:)), "c": #selector(NSText.copy(_:)), "v": #selector(NSText.paste(_:)), "a": #selector(NSText.selectAll(_:))][letter],
                let text = event.window?.firstResponder as? NSText
            {
                text.perform(edit, with: nil)
                return true
            }
            switch letter {
            case ",": turn(to: page == .list ? .settings : .list)
            case "r" where page == .list: refresh()
            // While signed out, the commands on the page can be copied.
            case "c" where page == .list && !isSignedOut: if let row = row ?? selectedRows.first { act(.copyLink, on: row, always: true) }
            case "1" where !isSignedOut && !isFirstCheck: show(.reviews)
            case "2" where !isSignedOut && !isFirstCheck: show(.mine)
            case "z" where page == .list: undo()
            case "p": togglePin()
            case "." where page == .list: if let row { MenuArea.show(row.id) }
            case "w": close()
            default: return false
            }
            return true
        }
        guard flags.isEmpty || flags == .shift else { return false }
        if event.keyCode == 53 {
            // A menu that is open takes esc itself.
            switch selection.escape(inSettings: page == .settings) {
            case .unselect: unselectAll()
            case .back: turn(to: .list)
            case .close: close()
            }
            return true
        }
        if event.keyCode == 48 {
            isTabbing = true
            return false
        }
        guard page == .list else { return false }
        // Where ? is depends on the keyboard, and it needs ⇧ on most.
        if event.characters == "?" {
            toggleKeys()
            return true
        }
        if flags == .shift, event.keyCode == 36 || event.keyCode == 76, !isTabbing {
            if let row, let stack = menuActions(on: row).lazy.compactMap({ if case .openStack(let number) = $0 { number } else { nil } }).first { run(.openStack(stack), on: row) }
            return true
        }
        if flags == .shift, event.keyCode == 125 || event.keyCode == 126 {
            isTabbing = false
            extendSelection(event.keyCode == 125 ? 1 : -1)
            return true
        }
        guard flags.isEmpty else { return false }
        switch (event.keyCode, letter) {
        case (125, _), (_, "j"): isTabbing = false; move(1)
        case (126, _), (_, "k"): isTabbing = false; move(-1)
        case (123, _), (124, _):
            isTabbing = false
            if let repository = selectedHeading { fold(repository, event.keyCode == 123) }
        case (36, _) where !isTabbing, (76, _) where !isTabbing:
            if let row { act(.open, on: row) } else if case .repository(let name) = selected { toggle(name) }
        case (51, _) where !isTabbing: if let row, selection.allows(.clear, for: row, among: rows(for: row)) { act(.clear, on: row) }
        case (49, _) where !isTabbing:
            switch spaceKey(at: selected, hasReviewed: tab == .reviews && !board.reviewed.isEmpty && !isSignedOut) {
            case .fold(let name): toggle(name)
            case .reviewed: toggleReviewed()
            case nil: break
            }
        default: return false
        }
        return true
    }

    // MARK: Settings

    func startRecording() {
        recording = .waiting
        _ = useShortcut(nil)
    }

    func stopRecording() {
        recording = .off
        _ = useShortcut(shortcut)
    }

    private func record(_ event: NSEvent) -> Bool {
        if event.keyCode == 53 {
            stopRecording()
            return true
        }
        guard recording == .waiting, let new = Shortcut(event) else { return recording == .waiting }
        if let problem = new.problem {
            recording = .refused(problem)
        } else if !useShortcut(new) {
            recording = .refused("macOS didn’t accept **\(new.keys.joined())**. Try other keys.")
        } else {
            shortcut = new
            defaults.set(try? JSONEncoder().encode(new), forKey: "shortcut")
            recording = .off
        }
        return true
    }

    /// On by default: asked for once, the first time the installed app runs.
    func openAtLoginByDefault() {
        let folders = [URL.applicationDirectory, URL.homeDirectory.appending(path: "Applications")].map { $0.standardizedFileURL.path + "/" }
        guard !defaults.bool(forKey: "askedForLogin"), folders.contains(where: { Bundle.main.bundleURL.standardizedFileURL.path.hasPrefix($0) }) else { return }
        defaults.set(true, forKey: "askedForLogin")
        setOpensAtLogin(true)
    }

    func setOpensAtLogin(_ opens: Bool) {
        if opens { try? SMAppService.mainApp.register() } else { try? SMAppService.mainApp.unregister() }
        readLoginItem()
        if loginNeedsApproval, opens, isOpen { SMAppService.openSystemSettingsLoginItems() }
    }

    private func readLoginItem() {
        let status = SMAppService.mainApp.status
        opensAtLogin = status == .enabled
        loginNeedsApproval = status == .requiresApproval
    }

    // MARK: For the pictures of every state

    /// Selects rows as ⌘→ would.
    func pretend(keyedTo stop: Stop) { (selected, isByKey) = (stop, true) }

    func pretend(selecting keys: [Key], refused: String? = nil) {
        for key in keys { select(key, true) }
        if let refused { footnote = Footnote(text: refused, isDone: false) }
    }

    func pretend(trouble: Trouble? = nil, isChecking: Bool = false, recording: Recording = .off, opensAtLogin: Bool = true, checkedAt: Date? = .now, chatTrouble: String? = nil, hasCopied: Bool = false) {
        footnote = hasCopied ? Footnote(text: "Link copied", isDone: true) : nil
        self.chatTrouble = chatTrouble
        self.trouble = trouble
        self.isChecking = isChecking
        self.recording = recording
        self.opensAtLogin = opensAtLogin
        self.checkedAt = checkedAt
    }
}

/// A line in the footer for a moment. Done ones have a check.
struct Footnote: Equatable {
    var text: String
    var isDone: Bool
}
