import AppKit
import Observation
import SwiftUI

/// People's pictures from GitHub, kept while the app runs.
@MainActor @Observable
final class Avatars {
    static let shared = Avatars()
    private var images: [String: NSImage] = [:]
    @ObservationIgnored private var asked: [String: Date] = [:]

    func image(_ login: String, at url: URL?) -> NSImage? {
        if let image = images[login] { return image }
        load(login, at: url)
        return nil
    }

    private func load(_ login: String, at url: URL?) {
        guard let url, url.scheme == "https", url.host?.hasSuffix(".githubusercontent.com") == true, Date.now.timeIntervalSince(asked[login] ?? .distantPast) > 300 else { return }
        asked[login] = .now
        Task {
            let small = url.appending(queryItems: [URLQueryItem(name: "s", value: "48")])
            guard let (data, _) = try? await URLSession.shared.data(from: small), let image = NSImage(data: data) else { return }
            images[login] = image
        }
    }
}

struct Avatar: View {
    var login: String
    var url: URL?
    @Environment(\.theme) private var theme
    private static let colors = [0x3f6fb5, 0x8a5a9e, 0x2f7d74, 0x7a6a2c, 0xa3592f, 0x56616f, 0x4d7a3a, 0x9a4a6b].map { Color(hex: $0) }

    /// "dana-k" becomes "DK", "dana" "DA".
    private var initials: String {
        let parts = login.split { !$0.isLetter && !$0.isNumber }
        return (parts.count > 1 ? parts.prefix(2).compactMap(\.first).map(String.init).joined() : String(login.prefix(2))).uppercased()
    }

    var body: some View {
        Group {
            if let image = Avatars.shared.image(login, at: url) {
                Image(nsImage: image).resizable().interpolation(.high)
            } else {
                Text(initials).font(.system(size: 11, weight: .semibold)).foregroundStyle(.white).frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Avatar.colors[login.unicodeScalars.reduce(0) { $0 + Int($1.value) } % Avatar.colors.count])
            }
        }
        .frame(width: 24, height: 24).clipShape(.circle).overlay { Circle().strokeBorder(theme.photo) }.accessibilityHidden(true)
    }
}
