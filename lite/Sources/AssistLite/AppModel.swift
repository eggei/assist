import Accessibility
import AppKit
import LiteCore
import Network
import Observation
import ServiceManagement
import UniformTypeIdentifiers

/// Everything the windows show, and everything you can do.
@MainActor @Observable
final class AppModel {
    enum Page { case list, settings }
    typealias Tab = LiteCore.Tab
    enum Recording: Equatable { case off, waiting, refused(String) }
    /// What a swipe or a key does with a row, besides opening it.
    enum RowAction { case chat, resume, snooze, wake, clear }

    /// A row that is moved aside.
    struct Pull: Equatable {
        var key: Key
        var swipe: Swipe
        /// How far the fingers have gone. The row follows as far as it can.
        var reach: Double
        /// The fingers, or the mouse button, are still down.
        var isHeld: Bool

        var x: Double { isHeld ? swipe.offset(for: reach) : reach }
    }

    private(set) var board = Board()
    private(set) var login: String?
    private(set) var checkedAt: Date?
    private(set) var trouble: Trouble?
    private(set) var isChecking = false
    /// Light at the notch: something new arrived and you have not looked yet.
    private(set) var isGlowing = false
    private(set) var isOpen = false
    var page = Page.list
    private(set) var tab: Tab { didSet { saved.memory.tab = tab } }
    /// The repositories that are folded, on each tab.
    private var folded: [Tab: Set<String>] { didSet { saved.memory.folded = folded } }
    var selected: Stop? { didSet { if pull?.key != selected?.row { pull = nil } } }
    private(set) var pull: Pull?
    /// The keys of Refresh and Settings show while ⌘ is held.
    var holdsCommand = false
    var showsReviewed = false
    /// The footer lists every key.
    private(set) var showsKeys = false
    /// The link of a PR went to the clipboard a moment ago.
    private(set) var hasCopied = false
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
    @ObservationIgnored private var copiedEnd: Task<Void, Never>?
    @ObservationIgnored private var isTryingGlow = false
    @ObservationIgnored private var isAsleep = false
    /// Few of GitHub's requests were left at the last check.
    @ObservationIgnored private var isLow = false
    @ObservationIgnored private var wroteAt = Date.distantPast
    /// After Tab, Space and Enter belong to the focused button.
    @ObservationIgnored private var isTabbing = false
    /// What was selected on the other tab.
    @ObservationIgnored private var other: Stop?
    /// How wide the rows are. Not where: SwiftUI does not always say when they move, so `RowPlace` finds the one under the pointer.
    @ObservationIgnored var widths: [Key: CGFloat] = [:]
    @ObservationIgnored private var fingers = Fingers()
    /// The row the fingers move.
    @ObservationIgnored private var swiped: Row?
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
        checkedAt = .now
        trouble = nil
        show()
        // The list hardly changes, so do not write it at every check.
        if Date.now.timeIntervalSince(wroteAt) > 600 { write() }
    }

    /// Sorts the list again after a check or a click.
    private func show() {
        let before = stops, old = board
        board = Board(saved.snapshot, memory: saved.memory, me: login ?? "")
        let after = stops
        // The selected row moved away: take the one that slid into its place.
        if selected.map(after.contains) != true { selected = after.follower(of: selected, in: before) }
        if !saved.memory.announce(board).isEmpty { glow() }
        if !isTryingGlow, board.news.isEmpty, !board.waiting.contains(where: \.isNew) { isGlowing = false }
        if old.waiting.map(\.signature) != board.waiting.map(\.signature) || old.news.map(\.signature) != board.news.map(\.signature) || old.reviewed.map(\.id) != board.reviewed.map(\.id) { write() }
    }

    func write() {
        wroteAt = .now
        saved.write()
    }

    private func glow() {
        guard glows, usesNotch else { return }
        isGlowing = true
        isTryingGlow = false
        glowEnd?.cancel()
        // You are looking at the list already, so a moment is enough.
        if isOpen { endGlowSoon() }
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
        guard !isOpen else { return }
        page = .list
        showsReviewed = false
        showsKeys = false
        hasCopied = false
        holdsCommand = false
        selected = stops.start
        pull = nil
        findOpenChats()
        other = nil
        isTabbing = false
        readLoginItem()
        isOpen = true
        isGlowing = false
        isTryingGlow = false
        glowEnd?.cancel()
    }

    func close() {
        if recording != .off { stopRecording() }
        pull = nil
        chatTrouble = nil
        isOpen = false
    }

    func toggle() { isOpen ? close() : open() }

    func open(_ row: Row) {
        visit(row.url)
        close()
        saved.memory.open(row, in: saved.snapshot)
        show()
        write()
    }

    // MARK: Swipes, chats and snoozes

    /// The button on that side of the row. A swipe left shows the one on the right.
    func action(_ side: Swipe.Side, on row: Row) -> RowAction? {
        switch side {
        case .right: canResume(row.id) ? .resume : .chat
        case .left where tab == .mine: row.isClearable ? .clear : nil
        case .left: row.snooze == nil ? .snooze : .wake
        }
    }

    /// Rows in Reviewed have one line, so their buttons do too.
    func isSlim(_ row: Row) -> Bool { tab == .reviews && board.reviewed.contains { $0.id == row.id } }

    /// Moves a row further aside.
    func pull(_ row: Row, by distance: Double) {
        if pull?.key != row.id || pull?.isHeld != true {
            let start = pull?.key == row.id ? pull?.x ?? 0 : 0, isSlim = isSlim(row)
            func width(_ side: Swipe.Side) -> Double? { action(side, on: row)?.width(isSlim: isSlim) }
            let swipe = Swipe(width: Double(widths[row.id] ?? PanelView.width), left: width(.left), right: width(.right))
            selected = .row(row.id)
            pull = Pull(key: row.id, swipe: swipe, reach: start, isHeld: true)
        }
        guard var now = pull else { return }
        // Turning around at the end moves the row right away.
        now.reach = min(max(now.reach + distance, -now.swipe.width), now.swipe.width)
        pull = now
    }

    func letGo() {
        guard var now = pull, now.isHeld, let row = walk.first(where: { $0.id == now.key }) else { return pull = nil }
        switch now.swipe.end(at: now.x) {
        case .close: pull = nil
        case .open(let side):
            now.reach = now.swipe.rest(side)
            now.isHeld = false
            pull = now
        case .act(let side):
            pull = nil
            if let action = action(side, on: row) { run(action, on: row) }
        }
    }

    /// While a row is aside, a click on any row only puts it back.
    func click(_ row: Row) { if pull != nil { pull = nil } else { open(row) } }

    func run(_ action: RowAction, on row: Row) {
        pull = nil
        let rows = walk, at = rows.firstIndex { $0.id == row.id }
        let next = at.flatMap { i in i + 1 < rows.count ? rows[i + 1] : i > 0 ? rows[i - 1] : nil }
        switch action {
        case .chat, .resume: return chat(about: row)
        case .snooze: saved.memory.snooze(row.id, for: nap, now: .now)
        case .wake:
            saved.memory.unsnooze(row.id)
            // It is back because you said so, so nothing glows for it.
            _ = saved.memory.announce(Board(saved.snapshot, memory: saved.memory, me: login ?? ""))
        case .clear: saved.memory.open(row, in: saved.snapshot)
        }
        show()
        // A review request only loses its dot. Anything else has moved, so go on with the next row.
        if let next, action != .clear || board.row(row.id)?.reason != row.reason, walk.contains(where: { $0.id == next.id }) { selected = .row(next.id) }
        reveal = selected
        write()
    }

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
                try await Terminal.start(key, command.lines(prompt, chat: chat, isAgain: old != nil), folder: folder, in: terminal, own: ownTerminal)
                saved.memory.chats[key] = chat
                write()
            } catch {
                comeBack(to: key, on: tab)
                chatTrouble = (error as? Terminal.Failure)?.text ?? "The chat did not open."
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
        NSApp.activate()
        dialog.begin { [weak self] answer in
            MainActor.assumeIsolated {
                if answer == .OK, let app = dialog.url { self?.terminal = .app(app) }
                self?.open()
                self?.page = .settings
            }
        }
    }

    /// True when the scroll moved a row, so the list stays where it is.
    func scroll(_ event: NSEvent) -> Bool {
        let point = event.locationInWindow
        let phase: Fingers.Phase =
            event.momentumPhase != [] ? .glides : event.phase.contains(.began) ? .began : event.phase.contains(.ended) ? .ended : event.phase.contains(.cancelled) ? .cancelled : .moved
        // A mouse wheel has no phases, and only moves the list.
        guard phase != .moved || event.phase.contains(.changed) else { return false }
        let x = event.scrollingDeltaX * (event.isDirectionInvertedFromDevice ? 1 : -1)
        switch fingers.feel(phase, x: x, y: event.scrollingDeltaY, at: (point.x, point.y)) {
        case .list:
            // Left over from a swipe whose end never came.
            if swiped != nil, pull?.isHeld == true { pull = nil }
            swiped = nil
            return false
        case .start(let x):
            let key = event.window.flatMap { RowPlace.key(at: point, in: $0) }
            swiped = walk.first { $0.id == key }
            if let swiped { pull(swiped, by: x) }
        case .move(let x): if let swiped { pull(swiped, by: x) }
        case .glide: break
        case .letGo, .cancel:
            if swiped != nil { if phase == .ended { letGo() } else { pull = nil } }
            // The list gets the end of what it saw begin.
            return false
        }
        return swiped != nil
    }

    /// Goes to a tab, where what you had selected still is.
    func show(_ new: Tab) {
        page = .list
        guard new != tab else { return }
        (tab, selected, other) = (new, other, selected)
        if selected.map(stops.contains) != true { selected = stops.start }
        reveal = selected
        write()
    }

    /// Folds a repository or opens it, on this tab only. It stays like that the next time.
    func fold(_ repository: String, _ folds: Bool) {
        guard folds != isFolded(repository) else { return }
        // Whatever was selected in it is hidden now.
        if folds { selected = .repository(repository) }
        if folds { folded[tab, default: []].insert(repository) } else { folded[tab]?.remove(repository) }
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
        visit(url)
        close()
    }

    func toggleKeys() { showsKeys.toggle() }

    /// Puts the link of a PR on the clipboard, and says so for a moment.
    func copyLink(of row: Row) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(row.subject.url.absoluteString, forType: .string)
        AccessibilityNotification.Announcement("Link copied").post()
        hasCopied = true
        copiedEnd?.cancel()
        copiedEnd = Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { self?.hasCopied = false }
        }
    }

    func toggleReviewed() {
        showsReviewed.toggle()
        if showsReviewed {
            selected = board.reviewed.first.map { .row($0.id) }
            reveal = selected
        } else if selected.map(stops.contains) != true {
            selected = stops.last
            reveal = selected
        }
    }

    private func move(_ step: Int) {
        let all = stops
        guard !all.isEmpty else { return }
        let at = all.firstIndex { $0 == selected }
        selected = all[at.map { min(max($0 + step, 0), all.count - 1) } ?? 0]
        reveal = selected
    }

    /// The one whose heading or row is selected. Reviewed is not sorted by repository.
    var selectedRepository: String? {
        switch selected {
        case .repository(let name): name
        case .row(let key): board.reviewed.contains { $0.id == key } ? nil : key.repo
        case nil: nil
        }
    }

    /// True when the list used the key.
    func press(_ event: NSEvent) -> Bool {
        if recording != .off { return record(event) }
        let flags = event.modifierFlags.intersection(Shortcut.modifiers)
        let letter = event.charactersIgnoringModifiers?.lowercased() ?? ""
        let row = page == .list ? selectedRow : nil
        if flags == .command {
            switch event.keyCode {
            case 36 where page == .list, 76 where page == .list:
                if let row, let action = action(.right, on: row) { run(action, on: row) }
                return true
            case 51 where page == .list:
                if tab == .reviews, let row, let action = action(.left, on: row) { run(action, on: row) }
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
            case ",": page = page == .list ? .settings : .list
            case "r" where page == .list: refresh()
            // While signed out, the commands on the page can be copied.
            case "c" where page == .list && !isSignedOut: if let row { copyLink(of: row) }
            case "1" where !isSignedOut && !isFirstCheck: show(.reviews)
            case "2" where !isSignedOut && !isFirstCheck: show(.mine)
            case "w": close()
            default: return false
            }
            return true
        }
        guard flags.isEmpty || flags == .shift else { return false }
        if event.keyCode == 53 {
            if page == .settings { page = .list } else if pull != nil { pull = nil } else { close() }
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
            if let row, let number = row.stack?.number { openStack(number, of: row.id) }
            return true
        }
        guard flags.isEmpty else { return false }
        switch (event.keyCode, letter) {
        case (125, _), (_, "j"): isTabbing = false; move(1)
        case (126, _), (_, "k"): isTabbing = false; move(-1)
        case (123, _), (124, _):
            isTabbing = false
            if let repository = selectedRepository { fold(repository, event.keyCode == 123) }
        case (36, _) where !isTabbing, (76, _) where !isTabbing:
            if let row { open(row) } else if case .repository(let name) = selected { toggle(name) }
        case (51, _) where !isTabbing: if let row, row.isClearable { run(.clear, on: row) }
        case (49, _) where !isTabbing: if tab == .reviews, !board.reviewed.isEmpty, !isSignedOut { toggleReviewed() }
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
            recording = .refused("macOS did not accept **\(new.keys.joined())**. Try other keys.")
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

    func pretend(trouble: Trouble? = nil, isChecking: Bool = false, recording: Recording = .off, opensAtLogin: Bool = true, checkedAt: Date? = .now, chatTrouble: String? = nil, hasCopied: Bool = false) {
        self.hasCopied = hasCopied
        self.chatTrouble = chatTrouble
        self.trouble = trouble
        self.isChecking = isChecking
        self.recording = recording
        self.opensAtLogin = opensAtLogin
        self.checkedAt = checkedAt
    }
}
