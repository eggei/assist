import Foundation

/// True when one of the addresses is the repository's, in any form git takes: git@github.com:owner/repo.git, https://github.com/owner/repo.
public func isRepo(_ repo: String, _ remotes: [String]) -> Bool {
    remotes.contains { remote in
        let name = remote.split { $0 == "/" || $0 == ":" }.suffix(2).joined(separator: "/").lowercased()
        return (name.hasSuffix(".git") ? String(name.dropLast(4)) : name) == repo.lowercased()
    }
}

/// The folders of the repositories in assist's `config.toml`.
public func watchedFolders(_ config: String) -> [String] {
    guard let list = config.firstRange(of: /(?m)^repos\s*=\s*\[/) else { return [] }
    var folders: [String] = [], rest = config[list.upperBound...]
    // A quote in 'single' quotes cannot be escaped. "Double" ones read like JSON.
    while let found = rest.prefixMatch(of: /(?:\s|,|#.*)*(?:'([^'\n]*)'|("(?:[^"\\\n]|\\.)*"))/) {
        if let plain = found.1 { folders.append(String(plain)) }
        if let quoted = found.2, let text = try? JSONDecoder().decode(String.self, from: Data(quoted.utf8)) { folders.append(text) }
        rest = rest[found.range.upperBound...]
    }
    return folders
}
