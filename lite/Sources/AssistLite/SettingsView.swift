import SwiftUI

struct SettingsPage: View {
    var model: AppModel
    @Environment(\.theme) private var theme

    var body: some View {
        @Bindable var model = model
        HStack {
            Button { model.page = .list } label: {
                HStack(spacing: 5) { Icon(kind: .back, size: 15); Text("Settings") }
                    .font(.system(size: 14, weight: .semibold)).padding(.leading, 5).padding(.trailing, 8).frame(height: 28)
            }
            .buttonStyle(QuietStyle()).accessibilityLabel("Back to the list")
            Spacer()
            Keys("esc")
            Text("back").font(.system(size: 12)).foregroundStyle(theme.muted)
        }
        .padding(.leading, 8).padding(.trailing, 16).frame(height: 44)

        group("Indicator") {
            Toggle(isOn: $model.atNotch) {
                name("Show the count at the notch", model.hasNotch ? "When off, an icon in the menu bar shows it." : "This screen has no notch, so the menu bar shows it.")
            }
            .disabled(!model.hasNotch).padding(.horizontal, 16).padding(.vertical, 9)
            Toggle(isOn: $model.glows) {
                name("Glow when something new arrives", model.usesNotch ? "For reviews, comments, mentions and failed checks. Never for commits." : "Needs the count at the notch.")
            }
            .disabled(!model.usesNotch).padding(.horizontal, 16).padding(.vertical, 9)
            if model.usesNotch {
                HStack(spacing: 16) {
                    name("See the glow", "Lights up the notch for 7 seconds.").frame(maxWidth: .infinity, alignment: .leading)
                    Button("Show the glow") { model.tryGlow() }.buttonStyle(PushStyle())
                }
                .padding(.horizontal, 16).padding(.vertical, 9)
            }
        }
        group("Shortcut") { shortcut.padding(.horizontal, 16).padding(.vertical, 9) }
        group("Keys in the list") {
            Grid(horizontalSpacing: 28, verticalSpacing: 4) {
                GridRow { pair("Move", "↑", "↓", "J", "K"); pair("Refresh", "⌘ R") }
                GridRow { pair("Open on GitHub", "↵"); pair("Settings", "⌘ ,") }
                GridRow { pair("Show reviewed", "Space"); pair("Close", "esc") }
                GridRow { pair("Reviews", "⌘ 1"); pair("Mine", "⌘ 2") }
            }
            .padding(.init(top: 5, leading: 16, bottom: 6, trailing: 16))
        }
        group("General") {
            Toggle(isOn: Binding(get: { model.opensAtLogin }, set: { model.setOpensAtLogin($0) })) {
                name("Open at login", model.loginNeedsApproval ? "Allow it in System Settings, under Login Items." : nil)
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
            HStack(spacing: 16) {
                name("GitHub", account).frame(maxWidth: .infinity, alignment: .leading)
                if model.isSignedOut { Button("Sign in") { model.page = .list }.buttonStyle(PushStyle()) }
            }
            .padding(.horizontal, 16).padding(.vertical, 9)
        }
        HStack {
            Text("assist lite \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0")").foregroundStyle(theme.muted)
            Spacer()
            QuitButton()
        }
        .font(.system(size: 12)).padding(.horizontal, 16).frame(height: 41)
        .overlay(alignment: .top) { theme.line.frame(height: 1) }
    }

    private var account: String {
        if model.trouble == .noCLI { return "GitHub CLI is missing, so the list has stopped." }
        if model.isSignedOut { return "GitHub CLI is signed out, so the list has stopped." }
        return "\(model.login ?? "Signing in"), through GitHub CLI. Checks every 30 seconds."
    }

    @ViewBuilder private var shortcut: some View {
        HStack(spacing: 10) {
            switch model.recording {
            case .off:
                name("Open the list", "Works in any app.").frame(maxWidth: .infinity, alignment: .leading)
                Keys(model.shortcut.keys)
                Button("Change") { model.startRecording() }.buttonStyle(PushStyle()).accessibilityLabel("Change the shortcut")
            case .waiting:
                name("Open the list", "Press the new keys, or **esc** to cancel.").frame(maxWidth: .infinity, alignment: .leading)
                Text("Waiting for keys").font(.system(size: 12, weight: .medium)).padding(.horizontal, 10).frame(height: 28)
                    .background(theme.button, in: .rect(cornerRadius: 7)).overlay { RoundedRectangle(cornerRadius: 7).strokeBorder(theme.ink, lineWidth: 2) }
            case .refused(let why):
                name("Open the list", why).frame(maxWidth: .infinity, alignment: .leading)
                Button("Try again") { model.startRecording() }.buttonStyle(PushStyle())
                Button("Cancel") { model.stopRecording() }.buttonStyle(PushStyle())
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
