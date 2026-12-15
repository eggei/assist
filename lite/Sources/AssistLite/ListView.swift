import AppKit
import LiteCore
import SwiftUI

/// The panel under the notch or the menu bar icon.
struct PanelView: View {
    static let width: CGFloat = 460
    var model: AppModel
    /// The panel never grows past this.
    var maxHeight: CGFloat
    var resized: (CGFloat) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let theme = scheme == .dark ? Theme.dark : Theme.light
        VStack(spacing: 0) {
            switch model.page {
            case .list: ListPage(model: model, maxHeight: maxHeight)
            case .settings: SettingsPage(model: model, maxHeight: maxHeight)
            }
        }
        .environment(\.theme, theme)
        .font(.system(size: 13)).foregroundStyle(theme.ink)
        .frame(width: PanelView.width).fixedSize(horizontal: false, vertical: true)
        .background(theme.background)
        .clipShape(.rect(cornerRadius: 14))
        .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(theme.ring) }
        .gesture(drag(model, after: 4))
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { resized($0) }
        .frame(maxHeight: .infinity, alignment: .top)
    }
}

/// Moves the list. What you can click or scroll comes first.
@MainActor private func drag(_ model: AppModel, after distance: CGFloat) -> some Gesture {
    DragGesture(minimumDistance: distance).onChanged { _ in model.window?.drag() }.onEnded { _ in model.window?.drop() }
}

/// The header moves the list from anywhere, also from its buttons once the mouse is on its way: little else may be left on the screen.
struct Handle: ViewModifier {
    var model: AppModel
    func body(content: Content) -> some View { content.contentShape(.rect).highPriorityGesture(drag(model, after: 6)) }
}

/// Keeps the list open, whatever you click.
private struct PinButton: View {
    var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let isPinned = model.isPinned
        Button { model.togglePin() } label: {
            ZStack {
                if model.holdsCommand {
                    Keys("P")
                } else {
                    Icon(kind: .pin, size: 16).background { if isPinned { Mark(kind: .pin).fill() } }
                }
            }
            .frame(width: 28, height: 28).background(isPinned ? theme.selected : .clear, in: .rect(cornerRadius: 7))
        }
        .buttonStyle(QuietStyle()).foregroundStyle(isPinned ? theme.ink : theme.muted)
        .help(isPinned ? "Unpin, ⌘P" : "Pin: the list stays open, ⌘P")
        .accessibilityLabel("Keep the list open").accessibilityValue(isPinned ? "On" : "Off").accessibilityAddTraits(.isToggle)
    }
}

/// Only a pinned list has one.
struct CloseButton: View {
    var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        Button { model.unpinAndClose() } label: { Icon(kind: .cross, size: 18).frame(width: 28, height: 28) }
            .buttonStyle(QuietStyle()).foregroundStyle(theme.muted).help("Unpin and close").accessibilityLabel("Unpin and close the list")
    }
}

private struct ListPage: View {
    var model: AppModel
    var maxHeight: CGFloat
    @Environment(\.theme) private var theme
    /// For each tab: the one that goes away is measured once more, with the folds of the one that comes.
    @State private var contentHeights: [AppModel.Tab: CGFloat] = [:]
    @State private var bannerHeight: CGFloat = 0
    /// The keys stand in rows of three, above the line that is always there. In a short list they scroll, and leave room for a row.
    private var keysHeight: CGFloat {
        guard model.showsKeys else { return 0 }
        return min(CGFloat((keys.count + 2) / 3) * 26 + 11, max(37, maxHeight - 157 - bannerHeight))
    }

    var body: some View {
        let tab = model.tab, contentHeight = contentHeights[tab] ?? contentHeights.values.first ?? 0
        let height = min(contentHeight, maxHeight - 87 - keysHeight - bannerHeight)
        header
        VStack(spacing: 0) {
            if !model.selection.isEmpty { SelectionBar(model: model) }
            if let text = model.chatTrouble {
                banner(text) { Button("Settings") { model.page = .settings }.buttonStyle(PushStyle()) }
            } else if let text = bannerText {
                banner(text) { if case .limited = model.trouble {} else { Button("Try again") { model.refresh() }.buttonStyle(PushStyle()) } }
            } else {
                Color.clear.frame(height: 0)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bannerHeight = $0 }
        ScrollViewReader { scroll in
            ScrollView {
                content.padding(.init(top: 4, leading: 6, bottom: 6, trailing: 6))
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeights[tab] = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: height)
            .onChange(of: model.reveal) { _, key in if let key { scroll.scrollTo(key) } }
            .onChange(of: height) { old, new in if new < old, let selected = model.selected { scroll.scrollTo(selected) } }
            .id(tab)
        }
        footer
    }

    private var header: some View {
        HStack(spacing: 2) {
            if model.isSignedOut || model.isFirstCheck {
                Text(model.isFirstCheck && model.trouble == nil ? "Checking GitHub…" : "assist lite").font(.system(size: 14, weight: .semibold)).accessibilityAddTraits(.isHeader)
            } else {
                TabSwitch(model: model)
            }
            Spacer(minLength: 8)
            if let at = model.checkedAt, !model.isSignedOut {
                TimelineView(.periodic(from: .now, by: 1)) { time in
                    Text(age(of: at, now: time.date)).font(.system(size: 12)).monospacedDigit().foregroundStyle(theme.muted)
                }
                .padding(.trailing, 2)
            }
            // Not at the end: the x comes in there, and must not be under the second click of two.
            PinButton(model: model)
            Button { model.refresh() } label: {
                ZStack {
                    Spinner(isOn: model.isChecking).opacity(model.holdsCommand ? 0 : 1)
                    if model.holdsCommand { Keys("R") }
                }
                .frame(width: 28, height: 28)
            }
            .buttonStyle(QuietStyle()).foregroundStyle(theme.muted).help("Refresh, ⌘R").accessibilityLabel("Refresh")
            Button { model.page = .settings } label: {
                ZStack { if model.holdsCommand { Keys(",") } else { Icon(kind: .settings, size: 16) } }.frame(width: 28, height: 28)
            }
            .buttonStyle(QuietStyle()).foregroundStyle(theme.muted).help("Settings, ⌘,").accessibilityLabel("Settings")
            if model.isPinned { CloseButton(model: model) }
        }
        .padding(.leading, 16).padding(.trailing, 8).frame(height: 50)
        .overlay(alignment: .bottom) { theme.line.frame(height: 1) }
        .modifier(Handle(model: model))
    }

    private func age(of date: Date, now: Date) -> String {
        let seconds = Int(now.timeIntervalSince(date))
        return switch seconds {
        case ..<5: "just now"
        case ..<60: "\(seconds) s ago"
        case ..<3600: "\(seconds / 60) min ago"
        default: "\(seconds / 3600) h ago"
        }
    }

    private var bannerText: String? {
        let old = model.checkedAt.map { " This list is from \(age(of: $0, now: .now))." } ?? " It tries again every \(model.interval.name)."
        return switch model.trouble {
        case .offline: "Can’t reach GitHub.\(old)"
        case .failed(let why): "\(why)\(old)"
        case .limited(let until): "GitHub’s limit is used up. Next check at \(until.formatted(date: .omitted, time: .shortened))."
        case .noCLI, .signedOut, nil: nil
        }
    }

    private func banner(_ text: String, @ViewBuilder button: () -> some View) -> some View {
        HStack(spacing: 12) {
            Text(text).font(.system(size: 12)).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
            button()
        }
        .padding(.init(top: 10, leading: 16, bottom: 10, trailing: 12)).frame(minHeight: 48)
        .background(theme.note).overlay(alignment: .bottom) { theme.line.frame(height: 1) }
    }

    @ViewBuilder private var content: some View {
        VStack(spacing: 0) {
            if model.trouble == .signedOut {
                SetupView(title: "GitHub CLI is signed out", text: "assist lite uses its login. Sign in from a terminal, then check again.", commands: ["gh auth login"], check: model.refresh)
            } else if model.trouble == .noCLI {
                SetupView(
                    title: "GitHub CLI is missing", text: "assist lite uses its login. Install it and sign in from a terminal, then check again.",
                    commands: ["brew install gh", "gh auth login"], check: model.refresh)
            } else if model.isFirstCheck {
                Placeholder()
            } else {
                let repositories = model.board.repositories(model.tab)
                ForEach(repositories) { repository in
                    VStack(spacing: 0) {
                        RepositoryHeading(model: model, repository: repository).padding(.top, repository.id == repositories.first?.id ? 0 : 4)
                            .id(Stop.repository(repository.id))
                        if !model.isFolded(repository.id) {
                            ForEach(repository.news) { RowView(model: model, row: $0, isGrouped: false).id(Stop.row($0.id)) }
                            ForEach(repository.groups) { GroupView(model: model, group: $0) }
                        }
                    }
                    .opacity(fade(repository.id))
                }
                if repositories.isEmpty {
                    empty(model.tab == .mine ? "Your open PRs show up here, with new reviews and comments on top." : "New review requests, comments and mentions show up here.")
                }
                if model.tab == .reviews, !model.board.reviewed.isEmpty { reviewed }
            }
        }
    }

    private func empty(_ text: String) -> some View {
        VStack(spacing: 12) {
            HoopView(size: 64, ink: theme.ink).opacity(0.3)
            Text(text).lineSpacing(2).foregroundStyle(theme.muted).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
        }
        .padding(.init(top: 32, leading: 40, bottom: 26, trailing: 40)).frame(maxWidth: .infinity)
    }

    @ViewBuilder private var reviewed: some View {
        theme.line.frame(height: 1).padding(.init(top: 8, leading: 10, bottom: 4, trailing: 10))
        Button { model.toggleReviewed() } label: {
            HStack(spacing: 6) {
                Mark(kind: .caret).fill().frame(width: 10, height: 10).rotationEffect(.degrees(model.showsReviewed ? 90 : 0))
                Text("Reviewed").fontWeight(.semibold)
                Text("\(model.board.reviewed.count)").monospacedDigit().foregroundStyle(theme.muted)
                Spacer()
                Keys("Space")
            }
            .padding(.horizontal, 10).frame(height: 32)
        }
        .buttonStyle(QuietStyle(radius: 8)).accessibilityValue(model.showsReviewed ? "Open" : "Closed")
        if model.showsReviewed {
            ForEach(model.board.reviewed) { ReviewedRow(model: model, row: $0).id(Stop.row($0.id)).opacity(fade($0.id.repo)) }
        }
    }

    /// While you select in one repository, the others step back.
    private func fade(_ repository: String) -> Double { model.selection.repository.map { $0 == repository } == false ? 0.5 : 1 }

    private var footer: some View {
        VStack(spacing: 0) {
            if model.showsKeys { ScrollView { allKeys.padding(.top, 11) }.scrollBounceBehavior(.basedOnSize).frame(height: keysHeight) }
            HStack(spacing: 12) {
                Button { model.toggleKeys() } label: { hint(Hint(["?"], model.showsKeys ? "to hide shortcuts" : "to see shortcuts")).padding(.horizontal, 6).frame(height: 26) }
                    .buttonStyle(QuietStyle()).padding(.leading, -6)
                    .accessibilityLabel(model.showsKeys ? "Hide shortcuts" : "Show shortcuts")
                Spacer(minLength: 0)
                if let note = model.footnote {
                    HStack(spacing: 5) {
                        if note.isDone { Icon(kind: .check, size: 13, weight: 2.4) }
                        Text(note.text).lineLimit(1)
                    }
                    .accessibilityHidden(true)
                } else if model.showsKeys, !model.selection.isEmpty {
                    hint(Hint(["esc"], "unselect all")).accessibilityHidden(true)
                } else if model.showsKeys, !model.isPinned {
                    hint(Hint(["esc"], "close")).accessibilityHidden(true)
                }
                QuitButton()
            }
            .frame(height: 37)
        }
        .font(.system(size: 12)).foregroundStyle(theme.muted).padding(.horizontal, 16)
        .overlay(alignment: .top) { theme.line.frame(height: 1) }
    }

    private struct Hint {
        var keys: [String]
        var word: String
        /// What a key cannot do now is dimmed.
        var works: Bool

        init(_ keys: [String], _ word: String, works: Bool = true) {
            self.keys = keys
            self.word = word
            self.works = works
        }
    }

    /// Every key of the list, with what it does to the selected row. They keep their places, so the eye finds them again.
    private var keys: [Hint] {
        let isReady = !model.isSignedOut && !model.isFirstCheck
        // Nothing closes a pinned list but its x.
        let general =
            [Hint(["⌘ 1", "⌘ 2"], "tabs", works: isReady), Hint(["⌘ R"], "refresh"), Hint(["⌘ ,"], "settings"), Hint(["⌘ P"], model.isPinned ? "unpin" : "pin")]
            + (model.isPinned ? [] : [Hint(["⌘ W"], "close")])
        guard !model.stops.isEmpty else { return general + [Hint(model.shortcut.keys, "open anywhere")] }
        let row = model.selectedRow, isMine = model.tab == .mine
        let actions = row.map(model.menuActions) ?? []
        let heading = model.selectedHeading
        // ⌘ ↵ and ⌘ C take what is selected, wherever the cursor is.
        let isMany = model.selection.count > 1
        return [
            Hint(["↵"], heading.map { model.isFolded($0) ? "unfold" : "fold" } ?? "open"),
            Hint(["⌘ ↵"], isMany ? "one chat" : actions.contains(.resume) ? "resume chat" : "chat", works: row != nil || !model.selection.isEmpty),
            Hint(["⇧ ↵"], "open stack", works: actions.contains { if case .openStack = $0 { true } else { false } }),
            Hint(["⌘ C"], isMany ? "copy links" : "copy link", works: row != nil || !model.selection.isEmpty),
            Hint(["⌘ ⌫"], actions.contains(.wake) ? "wake now" : "snooze \(model.nap.short)", works: row != nil && !isMine),
            Hint(["⌫"], "clear", works: row.map { model.selection.allows(.clear, for: $0, among: model.rows(for: $0)) } == true),
            Hint(["⌘ ."], "menu", works: row != nil),
            Hint(["↑", "↓", "J", "K"], "move"),
            Hint(["←", "→"], "fold, unfold", works: heading != nil),
            // On a heading Space folds it, as ↵ does. Three keys and "fold, unfold" do not fit a third of the list.
            Hint(["Space"], heading.map { model.isFolded($0) ? "unfold" : "fold" } ?? "reviewed", works: heading != nil || !isMine && !model.board.reviewed.isEmpty),
            Hint(["⇧ ↑", "⇧ ↓"], "select", works: row != nil),
            // As in the bar over a selection: "select, unselect" is too long for a third of the list.
            Hint(["⌘ →", "⌘ ←"], "add, remove", works: row != nil),
        ] + general
    }

    private var allKeys: some View {
        let keys = keys
        return Grid(alignment: .leading, horizontalSpacing: 0, verticalSpacing: 0) {
            ForEach(Array(stride(from: 0, to: keys.count, by: 3)), id: \.self) { start in
                GridRow {
                    ForEach(start..<min(start + 3, keys.count), id: \.self) { i in
                        hint(keys[i]).opacity(keys[i].works ? 1 : 0.38).frame(maxWidth: .infinity, alignment: .leading).frame(height: 26)
                    }
                }
            }
        }
        .accessibilityHidden(true)
    }

    private func hint(_ hint: Hint) -> some View {
        HStack(spacing: 6) { Keys(hint.keys); Text(hint.word).fixedSize() }
    }
}

/// Over the list while rows are selected: how many, where, and what you can do with them.
private struct SelectionBar: View {
    var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        let count = model.selection.count
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                SelectedMark()
                Text("\(Text("\(count) selected").fontWeight(.semibold)) in \(Text(verbatim: model.selection.repository ?? ""))").foregroundStyle(theme.ink)
                Spacer(minLength: 8)
                Button { model.unselectAll() } label: { HStack(spacing: 6) { Text("Unselect all"); Keys(["esc"], isSmall: true) } }
                    .buttonStyle(PushStyle(isSmall: true))
            }
            .frame(height: 24)
            HStack(spacing: 14) {
                hint(["⇧↑↓"], "select")
                hint(["⌘→", "⌘←"], "add, remove")
                hint(["⌘C"], "copy links")
                hint(["⌘↵"], "one chat")
            }
            .frame(height: 16).accessibilityHidden(true)
        }
        .lineLimit(1).font(.system(size: 12)).foregroundStyle(theme.muted)
        .padding(.init(top: 8, leading: 16, bottom: 10, trailing: 10)).frame(maxWidth: .infinity, alignment: .leading)
        .background(theme.note).overlay(alignment: .bottom) { theme.line.frame(height: 1) }
        .accessibilityElement(children: .contain).accessibilityLabel("\(count) selected in \(model.selection.repository ?? "")")
    }

    private func hint(_ keys: [String], _ word: String) -> some View {
        HStack(spacing: 4) { Keys(keys, isSmall: true); Text(word).fixedSize() }
    }
}

/// Reviews and Mine, each with what waits there.
private struct TabSwitch: View {
    var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: 4) {
            tab(.reviews, "Reviews", key: "1", count: model.board.waiting.count)
            tab(.mine, "Mine", key: "2", count: model.board.news.count)
        }
        .padding(2).background(theme.track, in: .rect(cornerRadius: 9)).padding(.top, 4)
        .accessibilityElement(children: .contain).accessibilityLabel("Lists")
    }

    private func tab(_ tab: AppModel.Tab, _ word: String, key: String, count: Int) -> some View {
        let isOn = model.tab == tab
        return Button { model.show(tab) } label: {
            HStack(spacing: 7) {
                Text(word).font(.system(size: 13, weight: .semibold)).foregroundStyle(isOn ? theme.ink : theme.muted)
                Text("⌘\(key)").font(.system(size: 12)).foregroundStyle(theme.muted)
            }
            .lineLimit(1).fixedSize().padding(.leading, 15).padding(.trailing, 10).frame(height: 26)
            .background {
                if isOn {
                    RoundedRectangle(cornerRadius: 7).fill(theme.thumb).shadow(color: .black.opacity(0.16), radius: 1.5, y: 1)
                        .overlay { RoundedRectangle(cornerRadius: 7).stroke(.black.opacity(0.08), lineWidth: 0.5) }
                }
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .overlay(alignment: .topLeading) {
            if count > 0 {
                Text("\(count)").font(.system(size: 11, weight: .bold)).monospacedDigit().foregroundStyle(theme.onBadge).fixedSize()
                    .padding(.horizontal, 4).frame(minWidth: 16).frame(height: 16)
                    .background(theme.badge, in: .capsule)
                    .background { Capsule().inset(by: -1.5).fill(theme.background) }
                    .offset(x: -6, y: -7).allowsHitTesting(false)
            }
        }
        .accessibilityLabel(count == 0 ? word : tab == .mine ? "\(word), \(count) with news" : "\(word), \(count)")
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

/// The name of a repository, above its PRs. It folds them away.
private struct RepositoryHeading: View {
    var model: AppModel
    var repository: Repository
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityReduceMotion) private var isStill

    var body: some View {
        let isFolded = model.isFolded(repository.id), isSelected = model.selected == .repository(repository.id)
        let count = repository.rows.count, fresh = isFolded ? repository.fresh : 0
        let name = repository.id.split(separator: "/", maxSplits: 1).map(String.init)
        Button { model.toggle(repository.id) } label: {
            HStack(spacing: 6) {
                Mark(kind: .caret).fill().foregroundStyle(theme.muted).frame(width: 10, height: 10).rotationEffect(.degrees(isFolded ? 0 : 90))
                    .animation(isStill ? nil : .easeOut(duration: 0.15), value: isFolded)
                Icon(kind: .repository, size: 14).foregroundStyle(theme.muted)
                Text("\(Text(verbatim: name[0] + "/").foregroundStyle(theme.muted))\(Text(verbatim: name.last ?? "").fontWeight(.semibold))").lineLimit(1)
                Text("\(count)").monospacedDigit().foregroundStyle(theme.muted).fixedSize()
                Spacer(minLength: 8)
                if fresh > 0 {
                    HStack(spacing: 5) {
                        Circle().fill(Theme.orange).frame(width: 8, height: 8)
                        Text("\(fresh) new").font(.system(size: 12, weight: .semibold)).monospacedDigit().foregroundStyle(theme.news)
                    }
                    .fixedSize()
                }
                if isSelected { Keys(isFolded ? "→" : "←") }
            }
            .padding(.horizontal, 10).frame(height: 32).contentShape(.rect)
            .background(isSelected ? theme.selected : .clear, in: .rect(cornerRadius: 8))
        }
        .buttonStyle(.plain).modifier(Selects(model: model, stop: .repository(repository.id)))
        .accessibilityLabel("\(repository.id), \(count)\(fresh > 0 ? ", \(fresh) new" : "")")
        .accessibilityValue(isFolded ? "Folded" : "Open")
        .accessibilityAddTraits(isSelected ? [.isHeader, .isSelected] : .isHeader)
    }
}

/// The number of a stack. It opens the stack on GitHub.
private struct StackLink: View {
    var number: Int
    var open: () -> Void
    @Environment(\.theme) private var theme
    @State private var isOver = false

    var body: some View {
        Button(action: open) {
            HStack(spacing: 2) {
                Text(verbatim: "#\(number)").monospacedDigit().underline(color: isOver ? theme.ink : theme.dash)
                Icon(kind: .link, size: 10, weight: 2.6)
            }
            .fontWeight(.semibold).foregroundStyle(theme.ink).fixedSize().contentShape(.rect)
        }
        .buttonStyle(.plain).onHover { isOver = $0 }.help("Open stack #\(number) on GitHub").accessibilityLabel("Open stack \(number) on GitHub")
    }
}

/// A stack, or one row.
private struct GroupView: View {
    var model: AppModel
    var group: LiteCore.Group
    @Environment(\.theme) private var theme
    private var isMine: Bool { model.tab == .mine }

    var body: some View {
        if let stack = group.stack {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 4) {
                    Icon(kind: .stack, size: 13).foregroundStyle(theme.muted)
                    Text("\(Text(group.isWhole ? "Stack of \(stack.size)" : "Part of a stack of \(stack.size)").fontWeight(.semibold).foregroundStyle(theme.ink))\(group.isWhole ? " · on \(stack.base)" : isMine ? "" : " · \(group.rows.count) for you")")
                        .lineLimit(1)
                    if let number = group.number { StackLink(number: number) { model.openStack(number, of: group.id) }.padding(.leading, 4) }
                }
                .font(.system(size: 12)).foregroundStyle(theme.muted).padding(.vertical, 4)
                VStack(spacing: 0) { ForEach(group.rows) { RowView(model: model, row: $0, isGrouped: true).id(Stop.row($0.id)) } }
                    .padding(.leading, 6)
                    .overlay(alignment: .leading) {
                        Line().stroke(group.isWhole ? theme.rail : theme.dash, style: StrokeStyle(lineWidth: 2, dash: group.isWhole ? [] : [4, 4])).frame(width: 2)
                    }
                    .padding(.leading, 4)
            }
            .padding(.init(top: 4, leading: 10, bottom: 4, trailing: 0))
        } else {
            ForEach(group.rows) { RowView(model: model, row: $0, isGrouped: false).id(Stop.row($0.id)) }
        }
    }

    private struct Line: Shape {
        func path(in rect: CGRect) -> Path { Path { $0.move(to: CGPoint(x: rect.midX, y: 0)); $0.addLine(to: CGPoint(x: rect.midX, y: rect.maxY)) } }
    }
}

private struct RowView: View {
    var model: AppModel
    var row: Row
    var isGrouped: Bool
    @Environment(\.theme) private var theme
    private var isMine: Bool { model.tab == .mine }

    var body: some View {
        ActionRow(model: model, row: row) {
            HStack(spacing: 10) {
                SwiftUI.Group {
                    if isMine { StandingMark(row: row) } else { Avatar(login: row.subject.author.login, url: row.subject.author.avatar) }
                }
                .frame(maxHeight: .infinity, alignment: .top)
                VStack(alignment: .leading, spacing: 2) {
                    if let reason = row.reason {
                        HStack(spacing: 5) {
                            // Your own PRs have it in the circle in front.
                            if !isMine { Icon(kind: reason.mark, size: 13, weight: 2.4) }
                            Text(reason.text)
                        }
                        .font(.system(size: 12, weight: .semibold)).foregroundStyle(theme.news(reason.tone)).frame(height: 16)
                    }
                    Text(row.subject.title).fontWeight(.medium).frame(height: 17)
                    HStack(spacing: 4) {
                        Text(verbatim: isMine ? "#\(row.id.number)" : "\(row.subject.author.login) · #\(row.id.number)").layoutPriority(1)
                        if let status = row.status {
                            Text("·")
                            Text(status.text).fontWeight(status.tone == .calm ? .regular : .medium).foregroundStyle(theme.word(status.tone))
                        }
                        if row.stack != nil, !isGrouped {
                            Text("·")
                            Icon(kind: .stack, size: 13)
                            Text("in a stack")
                        }
                    }
                    .font(.system(size: 12)).foregroundStyle(theme.muted).frame(height: 16)
                }
                .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                if row.isNew { Circle().fill(Theme.orange).frame(width: 8, height: 8).accessibilityLabel("New, not opened yet") }
                if model.selected == .row(row.id) { Keys("↵") }
            }
            .padding(.horizontal, 10).padding(.vertical, 8).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// In front of your own PRs: the news, or where the PR stands.
private struct StandingMark: View {
    var row: Row
    @Environment(\.theme) private var theme

    var body: some View {
        let tone = row.reason?.tone ?? row.standing?.tone ?? .calm
        Icon(kind: row.reason?.mark ?? row.standing?.mark ?? .clock, size: 15, weight: 2.4)
            .foregroundStyle(tone == .calm ? theme.calm : theme.news(tone)).frame(width: 24, height: 24)
            .background(tone == .good ? theme.goodTint : tone == .bad ? theme.badTint : theme.calmTint, in: .circle)
    }
}

extension Theme {
    fileprivate func news(_ tone: Tone) -> Color { tone == .good ? goodNews : tone == .bad ? badNews : news }
    fileprivate func word(_ tone: Tone) -> Color { tone == .good ? good : tone == .bad ? bad : muted }
}

extension Reason {
    fileprivate var mark: Mark.Kind {
        switch self {
        case .reReview: .again
        case .comment, .commentFrom: .comment
        case .mention: .mention
        case .approved: .check
        case .changesRequested: .changes
        case .checksFailed: .cross
        case .conflicts: .warning
        }
    }
}

extension Standing {
    fileprivate var mark: Mark.Kind {
        switch self {
        case .ready, .approved: .check
        case .changesRequested: .changes
        case .checksFailed: .cross
        case .conflicts: .warning
        case .draft: .draft
        case .checksRunning, .unasked, .waiting: .clock
        }
    }
}

private struct ReviewedRow: View {
    var model: AppModel
    var row: Row
    @Environment(\.theme) private var theme

    private var state: (text: String, color: Color) {
        switch row.verdict {
        case .approved: ("You approved", theme.good)
        case .changesRequested: ("You asked for changes", theme.bad)
        case .dismissed: ("Your review was dismissed", theme.muted)
        case .commented, nil: ("You commented", theme.muted)
        }
    }

    var body: some View {
        ActionRow(model: model, row: row) {
            HStack(spacing: 8) {
                HStack(spacing: 4) {
                    Text(row.subject.title)
                    Text(verbatim: "#\(row.id.number)").foregroundStyle(theme.muted).layoutPriority(1)
                }
                .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                if let snooze = row.snooze {
                    TimelineView(.periodic(from: .now, by: 30)) { time in
                        HStack(spacing: 4) { Icon(kind: .moon, size: 12); Text("Snoozed, \(snooze.left(at: time.date))") }
                    }
                    .fontWeight(.medium).foregroundStyle(theme.muted).fixedSize()
                } else {
                    Text(state.text).fontWeight(.medium).foregroundStyle(state.color).fixedSize()
                }
                if model.selected == .row(row.id) { Keys("↵") }
            }
            .font(.system(size: 12)).padding(.leading, 26).padding(.trailing, 10).frame(height: 28)
        }
    }
}

/// How to sign in, with commands to copy.
private struct SetupView: View {
    var title: String
    var text: String
    var commands: [String]
    var check: () -> Void
    @Environment(\.theme) private var theme
    @State private var copied: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.system(size: 15, weight: .semibold))
                Text(text).lineSpacing(2).foregroundStyle(theme.muted).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(commands, id: \.self) { command in
                HStack {
                    Text(command).font(.system(size: 12, design: .monospaced)).textSelection(.enabled)
                    Spacer()
                    Button(copied == command ? "Copied" : "Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(command, forType: .string)
                        copied = command
                    }
                    .buttonStyle(PushStyle()).accessibilityLabel("Copy \(command)")
                }
                .padding(.init(top: 6, leading: 12, bottom: 6, trailing: 6)).background(theme.note, in: .rect(cornerRadius: 8))
            }
            Button("Check again", action: check).buttonStyle(PushStyle(isMain: true)).padding(.top, 2)
        }
        .padding(.init(top: 12, leading: 10, bottom: 8, trailing: 10)).frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Only for the first check: later ones keep the list on screen.
private struct Placeholder: View {
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityReduceMotion) private var isStill
    @State private var isDim = false
    /// What a row has left for its text, next to the face.
    private let room = PanelView.width - 66

    var body: some View {
        VStack(spacing: 8) {
            ForEach([(0.78, 0.46), (0.62, 0.52), (0.84, 0.40), (0.56, 0.48), (0.70, 0.44)], id: \.0) { wide, short in
                HStack(alignment: .top, spacing: 10) {
                    Circle().frame(width: 24, height: 24)
                    VStack(alignment: .leading, spacing: 8) {
                        Capsule().frame(width: room * wide, height: 10)
                        Capsule().frame(width: room * short, height: 8)
                    }
                    .padding(.top, 4)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 10).padding(.vertical, 8)
            }
        }
        .foregroundStyle(theme.bone).padding(.vertical, 8).opacity(isDim ? 0.5 : 1)
        .onAppear { if !isStill { withAnimation(.easeInOut(duration: 0.8).repeatForever()) { isDim = true } } }
        .accessibilityElement().accessibilityLabel("Loading")
    }
}

/// The refresh arrow. It turns while a check runs, and always finishes the turn.
private struct Spinner: View {
    var isOn: Bool
    @Environment(\.accessibilityReduceMotion) private var isStill
    @State private var turns = 0.0

    var body: some View {
        Icon(kind: .refresh, size: 15).rotationEffect(.degrees(turns * 360))
            .task(id: isOn) {
                // A canceled sleep ends the loop, and the turn that has begun still finishes.
                while isOn, !isStill, !Task.isCancelled {
                    withAnimation(.linear(duration: 0.7)) { turns += 1 }
                    try? await Task.sleep(for: .milliseconds(700))
                }
            }
    }
}
