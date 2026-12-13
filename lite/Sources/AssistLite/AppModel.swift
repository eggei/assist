import AppKit
import LiteCore
import Network
import Observation
import ServiceManagement

/// Everything the windows show, and everything you can do.
@MainActor @Observable
final class AppModel {
    enum Page { case list, settings }
    enum Tab { case reviews, mine }
    enum Recording: Equatable { case off, waiting, refused(String) }

    private(set) var board = Board()
    private(set) var login: String?
    private(set) var checkedAt: Date?
    private(set) var trouble: Trouble?
    private(set) var isChecking = false
    /// Light at the notch: something new arrived and you have not looked yet.
    private(set) var isGlowing = false
    private(set) var isOpen = false
    var page = Page.list
    private(set) var tab = Tab.reviews
    var selected: Key?
    /// The keys of Refresh and Settings show while ⌘ is held.
    var holdsCommand = false
    var showsReviewed = false
    /// Set when the arrow keys move the selection, so the list can scroll to it.
    private(set) var reveal: Key?
    private(set) var recording = Recording.off
    private(set) var opensAtLogin = false
    private(set) var loginNeedsApproval = false
    var hasNotch = true

    var atNotch: Bool { didSet { defaults.set(atNotch, forKey: "atNotch"); if !atNotch { isGlowing = false } } }
    var glows: Bool { didSet { defaults.set(glows, forKey: "glows"); if !glows { isGlowing = false } } }
    private(set) var shortcut: Shortcut

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var saved: Saved
    @ObservationIgnored private var checker: Checker
    @ObservationIgnored private var next: Task<Void, Never>?
    @ObservationIgnored private var glowEnd: Task<Void, Never>?
    @ObservationIgnored private var isTryingGlow = false
    @ObservationIgnored private var isAsleep = false
    @ObservationIgnored private var wroteAt = Date.distantPast
    /// After Tab, Space and Enter belong to the focused button.
    @ObservationIgnored private var isTabbing = false
    /// What was selected on the other tab.
    @ObservationIgnored private var other: Key?
    /// The tabs with something new since the list was last open.
    @ObservationIgnored private var fresh: Set<Tab> = []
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
        checker = Checker(login: saved.login, snapshot: saved.snapshot)
        login = saved.login
        checkedAt = saved.checkedAt
        if let login { board = Board(saved.snapshot, memory: saved.memory, me: login) }
    }

    // MARK: What the windows ask

    var isFirstCheck: Bool { checkedAt == nil && !isSignedOut }
    var isSignedOut: Bool { trouble == .signedOut || trouble == .noCLI }
    /// The list is old: GitHub cannot be reached or asks to wait.
    var isStale: Bool { trouble != nil && !isSignedOut }
    var usesNotch: Bool { atNotch && hasNotch }
    /// Rows in the order the arrow keys walk them.
    var walk: [Row] { isSignedOut ? [] : walk(tab) }
    private func walk(_ tab: Tab) -> [Row] {
        switch tab {
        case .reviews: board.waiting + (showsReviewed ? board.reviewed : [])
        case .mine: board.news + board.mine.flatMap(\.rows)
        }
    }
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
            var delay = Pace.normal
            do {
                let result = try await checker.check(floor: saved.memory.floor(now: .now))
                take(result)
                if result.isLow { delay = Pace.slow }
            } catch let found as Trouble {
                // One failed check is no news. Try again soon before saying so.
                let isRecent = checkedAt.map { Date.now.timeIntervalSince($0) < 75 } ?? false
                switch found {
                case .offline, .failed:
                    if isRecent { delay = 10 } else { trouble = found }
                case .limited(let until):
                    trouble = found
                    delay = max(5, until.timeIntervalSinceNow)
                case .noCLI, .signedOut:
                    trouble = found
                    isGlowing = false
                }
            } catch {}
            isChecking = false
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
        if saved.login != nil, saved.login != result.login { saved = Saved() }
        saved.login = result.login
        saved.snapshot = result.snapshot
        saved.memory.take(result.snapshot, now: .now)
        for (key, at) in result.read { saved.memory.acknowledge(key, upTo: at) }
        saved.checkedAt = .now
        login = result.login
        checkedAt = .now
        trouble = nil
        show()
        // The list hardly changes, so do not write it every 30 seconds.
        if Date.now.timeIntervalSince(wroteAt) > 600 { write() }
    }

    /// Sorts the list again after a check or a click.
    private func show() {
        let before = walk, at = before.firstIndex { $0.id == selected }, old = board
        board = Board(saved.snapshot, memory: saved.memory, me: login ?? "")
        let after = walk
        if !after.contains(where: { $0.id == selected }) {
            // The selected row moved away: take the one that slid into its place.
            let follower = at.flatMap { i in before.dropFirst(i + 1).first { row in after.contains { $0.id == row.id } } }
            selected = (follower ?? at.flatMap { after.isEmpty ? nil : after[min($0, after.count - 1)] } ?? after.first)?.id
        }
        let new = saved.memory.announce(board)
        if !new.isEmpty {
            if !isOpen { fresh.formUnion(new.map { saved.snapshot.mine.contains($0.id) ? .mine : .reviews }) }
            glow()
        }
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
        holdsCommand = false
        // Where the news is. With news on both, or none, Reviews comes first.
        tab = fresh == [.mine] || (fresh.isEmpty && board.waiting.isEmpty && !board.news.isEmpty) ? .mine : .reviews
        fresh = []
        selected = walk.first?.id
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

    /// Goes to a tab, where what you had selected still is.
    func show(_ new: Tab) {
        page = .list
        guard new != tab else { return }
        (tab, selected, other) = (new, other, selected)
        if !walk.contains(where: { $0.id == selected }) { selected = walk.first?.id }
        reveal = selected
    }

    func toggleReviewed() {
        showsReviewed.toggle()
        if showsReviewed {
            selected = board.reviewed.first?.id
            reveal = selected
        } else if !walk.contains(where: { $0.id == selected }) {
            selected = walk.last?.id
            reveal = selected
        }
    }

    private func move(_ step: Int) {
        let rows = walk
        guard !rows.isEmpty else { return }
        let at = rows.firstIndex { $0.id == selected }
        selected = rows[at.map { min(max($0 + step, 0), rows.count - 1) } ?? 0].id
        reveal = selected
    }

    /// True when the list used the key.
    func press(_ event: NSEvent) -> Bool {
        if recording != .off { return record(event) }
        let flags = event.modifierFlags.intersection(Shortcut.modifiers)
        let letter = event.charactersIgnoringModifiers?.lowercased() ?? ""
        if flags == .command {
            switch letter {
            case ",": page = page == .list ? .settings : .list
            case "r" where page == .list: refresh()
            case "1" where !isSignedOut && !isFirstCheck: show(.reviews)
            case "2" where !isSignedOut && !isFirstCheck: show(.mine)
            case "w": close()
            default: return false
            }
            return true
        }
        guard flags.isEmpty || flags == .shift else { return false }
        if event.keyCode == 53 {
            if page == .settings { page = .list } else { close() }
            return true
        }
        if event.keyCode == 48 {
            isTabbing = true
            return false
        }
        guard page == .list, flags.isEmpty else { return false }
        switch (event.keyCode, letter) {
        case (125, _), (_, "j"): isTabbing = false; move(1)
        case (126, _), (_, "k"): isTabbing = false; move(-1)
        case (36, _) where !isTabbing, (76, _) where !isTabbing:
            if let row = walk.first(where: { $0.id == selected }) { open(row) }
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

    func pretend(trouble: Trouble? = nil, isChecking: Bool = false, recording: Recording = .off, opensAtLogin: Bool = true, checkedAt: Date? = .now) {
        self.trouble = trouble
        self.isChecking = isChecking
        self.recording = recording
        self.opensAtLogin = opensAtLogin
        self.checkedAt = checkedAt
    }
}
