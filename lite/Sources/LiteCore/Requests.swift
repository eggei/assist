import Foundation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The requests to GitHub's REST API, which carry the token.
public enum GitHubAPI {
    /// A path such as /user, or a whole address GitHub gave, such as the next page. Nil unless it is on api.github.com.
    public static func url(_ path: String) -> URL? {
        let url = path.hasPrefix("https://") ? URL(string: path) : URL(string: "https://api.github.com" + path)
        guard let url, url.host == "api.github.com" else { return nil }
        return url
    }

    /// `tag` is the ETag of the answer before, which GitHub can confirm with "not modified".
    public static func request(_ url: URL, token: String, tag: String?) -> URLRequest {
        var request = URLRequest(url: url)
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let tag { request.setValue(tag, forHTTPHeaderField: "If-None-Match") }
        return request
    }
}

/// True for a profile picture's address, which is on GitHub's servers for pictures.
public func isAvatar(_ url: URL) -> Bool { url.scheme == "https" && url.host?.hasSuffix(".githubusercontent.com") == true }
