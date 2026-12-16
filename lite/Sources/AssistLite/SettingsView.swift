import LiteCore
import SwiftUI

struct SettingsPage: View {
    var model: AppModel
    var maxHeight: CGFloat
    @Environment(\.theme) private var theme
    @State private var contentHeight: CGFloat
    private static let frame: CGFloat = 91

    init(model: AppModel, maxHeight: CGFloat) {
        (self.model, self.maxHeight) = (model, maxHeight)
        // It goes on from the height of the list.
        _contentHeight = State(initialValue: max(0, model.height - SettingsPage.frame))
    }

    var body: some View {
        HStack {
            Button { model.turn(to: .list) } label: {
                HStack(spacing: 5) { Icon(kind: .back, size: 15, weight: .large); Text("Settings") }
                    .font(.system(size: 14, weight: .semibold)).padding(.leading, 5).padding(.trailing, 9).frame(height: 32)
            }
            .look(QuietStyle.icon).accessibilityLabel("Back to the list")
            Spacer()
            Keys("esc")
            Text("back").font(.system(size: 12)).foregroundStyle(theme.muted)
            if model.isPinned { CloseButton(model: model) }
        }
        .padding(.leading, 8).padding(.trailing, model.isPinned ? 8 : 16).frame(height: 50)
        .modifier(Handle(model: model))

        // As tall as it is, until the screen ends.
        ScrollView {
            VStack(spacing: 0) { groups }.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { new in withAnimation(model.motion?.animation) { contentHeight = new } }
                .modifier(Arrives(x: 8, animation: model.motion == nil ? nil : Motion.glide(0.18)))
        }
        .scrollBounceBehavior(.basedOnSize).frame(height: min(contentHeight, maxHeight - SettingsPage.frame))

        HStack {
            Text("assist lite \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0")").foregroundStyle(theme.muted)
            Spacer()
            QuitButton()
        }
        .font(.system(size: 12)).padding(.horizontal, 16).frame(height: 40).padding(.top, 1)
        .overlay(alignment: .top) { theme.line.frame(height: 1) }
    }

    @ViewBuilder private var groups: some View {
        @Bindable var model = model
        // All of it is about the notch. Without one the menu bar shows the count, and the choices stay for a screen that has one.
        if model.hasNotch {
            group("Indicator") { indicator }
        }
        group("Shortcut") { shortcut.padding(.horizontal, 16).padding(.vertical, 9) }
        group("Chat and snooze") {
            HStack(spacing: 16) {
                name("Chat command", "Gets the link of the PR, and the number of its stack.").frame(maxWidth: .infinity, alignment: .leading)
                field("Chat command", text: $model.chatCommand, hint: ChatCommand.standard).frame(width: 132)
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
            terminal
            HStack(spacing: 16) {
                name("Snooze for", "Then the PR comes back, with a dot if it waits on you.").frame(maxWidth: .infinity, alignment: .leading)
                choice("Snooze for", model.nap.name) {
                    Picker("Snooze for", selection: $model.nap) { ForEach(Nap.allCases, id: \.self) { Text($0.name) } }.pickerStyle(.inline).labelsHidden()
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
        }
        group("Keys in the list") {
            Grid(horizontalSpacing: 28, verticalSpacing: 4) {
                GridRow { pair("Move", "↑", "↓", "J", "K"); pair("Refresh", "⌘ R") }
                GridRow { pair("Open on GitHub", "↵"); pair("Settings", "⌘ ,") }
                GridRow { pair("Open the stack", "⇧ ↵"); pair("Copy the link", "⌘ C") }
                GridRow { pair("Chat", "⌘ ↵"); pair("Snooze", "⌘ ⌫") }
                GridRow { pair("Clear the news", "⌫"); pair("Show reviewed", "Space") }
                GridRow { pair("Reviews", "⌘ 1"); pair("Mine", "⌘ 2") }
                GridRow { pair("Fold, unfold", "Space", "←", "→"); pair("Show shortcuts", "?") }
                GridRow { pair("Open the menu", "⌘ ."); pair("Pin, unpin", "⌘ P") }
                GridRow { pair("Select", "⇧ ↑", "⇧ ↓"); pair("Select, unselect", "⌘ →", "⌘ ←") }
                GridRow {
                    if !model.isPinned { pair("Close", "esc", "⌘ W") }
                    pair("Undo", "⌘ Z")
                }
            }
            .padding(.init(top: 5, leading: 16, bottom: 6, trailing: 16))
        }
        group("General") {
            Toggle(isOn: Binding(get: { model.opensAtLogin }, set: { model.setOpensAtLogin($0) })) {
                name("Open at login", model.loginNeedsApproval ? "Allow it in System Settings, under Login Items." : nil)
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
            HStack(spacing: 16) {
                name("Check GitHub every", "Slower while GitHub’s limit runs low.").frame(maxWidth: .infinity, alignment: .leading)
                choice("Check GitHub every", model.interval.name) {
                    Picker("Check GitHub every", selection: $model.interval) { ForEach(Interval.allCases, id: \.self) { Text($0.name) } }.pickerStyle(.inline).labelsHidden()
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
            HStack(spacing: 16) {
                name("GitHub", account).frame(maxWidth: .infinity, alignment: .leading)
                if model.isSignedOut { Button("Sign in to GitHub") { model.turn(to: .list) }.look(PushStyle()) }
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
        }
    }

    @ViewBuilder private var indicator: some View {
        @Bindable var model = model
        Toggle(isOn: $model.atNotch) { name("Show the count at the notch", "When off, an icon in the menu bar shows it.") }
            .padding(.horizontal, 16).padding(.vertical, 9)
        Toggle(isOn: $model.glows) {
            name(
                "Glow when something new arrives",
                model.atNotch ? "For review requests, comments, mentions, and news on your own PRs. Never for commits." : "Needs the count at the notch.")
        }
        .disabled(!model.atNotch).padding(.horizontal, 16).padding(.vertical, 9)
        if model.atNotch {
            HStack(spacing: 16) {
                name("See the glow", "Lights up the notch for 7 seconds.").frame(maxWidth: .infinity, alignment: .leading)
                Button("Show the glow") { model.tryGlow() }.look(PushStyle())
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
        }
    }

    @ViewBuilder private var terminal: some View {
        @Bindable var model = model
        let standard = Terminal.standard.map(Terminal.name)
        let (button, text) =
            switch model.terminal {
            case .automatic: ("Automatic", standard.map { "Your Mac opens scripts with \($0)." } ?? "No terminal was found on this Mac.")
            case .app(let app): (Terminal.name(app), "Every chat opens here.")
            case .own: ("My command", "Write {chat} where the chat goes, or it goes at the end.")
            }
        VStack(spacing: 8) {
            HStack(spacing: 16) {
                name("Terminal", text).frame(maxWidth: .infinity, alignment: .leading)
                choice("Terminal", button) {
                    let use = Binding { model.terminal } set: { model.use($0) }
                    Toggle(isOn: checks(.automatic, use)) { Text(standard.map { "Automatic (\($0))" } ?? "Automatic") }
                    Section {
                        var apps = Terminal.installed
                        let _ = { if case .app(let app) = model.terminal, !apps.contains(app) { apps.append(app) } }()
                        ForEach(apps, id: \.self) { app in Toggle(Terminal.name(app), isOn: checks(.app(app), use)) }
                    }
                    Section {
                        Button("Choose an app…") { model.chooseTerminal() }
                        Toggle("Use my own command", isOn: checks(.own, use))
                    }
                }
            }
            if model.terminal == .own { field("Terminal command", text: $model.ownTerminal, hint: "wezterm start -- {chat}") }
        }
        .padding(.horizontal, 16).padding(.vertical, 9)
    }

    /// A check mark in a menu.
    private func checks(_ choice: TerminalChoice, _ chosen: Binding<TerminalChoice>) -> Binding<Bool> {
        Binding { chosen.wrappedValue == choice } set: { if $0 { chosen.wrappedValue = choice } }
    }

    private func choice(_ title: String, _ value: String, @ViewBuilder _ items: () -> some View) -> some View {
        Menu(content: items) { HStack(spacing: 6) { Text(value); Icon(kind: .choose, size: 11, weight: .semibold) } }
            .menuStyle(.button).menuIndicator(.hidden).look(PushStyle(end: 8)).fixedSize().accessibilityLabel("\(title), \(value)")
    }

    private func field(_ title: String, text: Binding<String>, hint: String) -> some View {
        TextField(title, text: text, prompt: Text(hint)).textFieldStyle(.plain).labelsHidden().autocorrectionDisabled()
            .font(.system(size: 12, design: .monospaced)).padding(.horizontal, 9).frame(height: 28)
            .background(theme.button, in: .rect(cornerRadius: 7)).overlay { RoundedRectangle(cornerRadius: 7).strokeBorder(theme.keyLine) }
    }

    private var account: String {
        if model.trouble == .noCLI { return "GitHub CLI is missing, so the list has stopped." }
        if model.isSignedOut { return "GitHub CLI is signed out, so the list has stopped." }
        return "\(model.login ?? "Signing in"), through GitHub CLI. Checks every \(model.interval.name)."
    }

    @ViewBuilder private var shortcut: some View {
        HStack(spacing: 10) {
            switch model.recording {
            case .off:
                name("Open the list", "Works in any app.").frame(maxWidth: .infinity, alignment: .leading)
                Keys(model.shortcut.keys)
                Button("Change shortcut") { model.startRecording() }.look(PushStyle())
            case .waiting:
                name("Open the list", "Press the new keys, or **esc** to cancel.").frame(maxWidth: .infinity, alignment: .leading)
                Text("Waiting for keys…").font(.system(size: 12, weight: .medium)).padding(.horizontal, 10).frame(height: 28)
                    .background(theme.button, in: .rect(cornerRadius: 7)).overlay { RoundedRectangle(cornerRadius: 7).strokeBorder(theme.ink, lineWidth: 2) }
            case .refused(let why):
                name("Open the list", why).frame(maxWidth: .infinity, alignment: .leading)
                Button("Try again") { model.startRecording() }.look(PushStyle())
                Button("Cancel") { model.stopRecording() }.look(PushStyle())
            }
        }
    }

    private func name(_ title: String, _ text: String?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).fontWeight(.medium)
            if let text { Text(LocalizedStringKey(text)).font(.system(size: 12)).foregroundStyle(theme.muted).fixedSize(horizontal: false, vertical: true) }
        }
        .accessibilityElement(children: .combine)
    }

    private func pair(_ word: String, _ keys: String...) -> some View {
        HStack(spacing: 8) { Text(word).font(.system(size: 12)).lineLimit(1).fixedSize(); Spacer(minLength: 0); Keys(keys) }.frame(height: 24)
    }

    private func group(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).font(.system(size: 12, weight: .semibold)).foregroundStyle(theme.muted).padding(.horizontal, 16).padding(.bottom, 2)
                .accessibilityAddTraits(.isHeader)
            content()
        }
        .toggleStyle(SwitchStyle())
        .padding(.top, 10).padding(.bottom, 6).frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .top) { theme.line.frame(height: 1) }
    }
}
