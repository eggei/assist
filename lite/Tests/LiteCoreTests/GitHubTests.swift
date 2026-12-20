import Foundation
import Testing

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

@testable import LiteCore

@Suite struct Mentions {
    @Test(arguments: ["@dana", "hey @Dana, look", "(@dana)", "cc @sam @dana.", "`x` @dana", "a ` b @dana"])
    func yes(_ text: String) { #expect(mentions("dana", in: text)) }

    @Test(arguments: ["dana", "@dana-k", "@danaher", "me@dana.com", "@dana/team", "> @dana said", "`@dana`", "```\n@dana\n```", ""])
    func no(_ text: String) { #expect(!mentions("dana", in: text)) }

    @Test func afterACodeBlock() { #expect(mentions("dana", in: "```\r\nx\r\n```\r\n@dana")) }
}

@Suite struct Answers {
    private let user = #"{"login":"dana","avatar_url":"https://a/1","type":"User"}"#

    @Test func search() throws {
        let json = """
            {"total_count":2,"incomplete_results":true,"items":[
            {"number":12,"title":"Add login","user":\(user),"html_url":"https://github.com/acme/web/pull/12","repository_url":"https://api.github.com/repos/acme/web","created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-02T10:00:00Z","body":"cc @me","pull_request":{"url":"x"}},
            {"number":13,"title":"Bug","user":null,"html_url":"https://github.com/acme/web/issues/13","repository_url":"https://api.github.com/repos/acme/web","created_at":"2026-12-01T10:00:00Z","updated_at":"2026-12-02T10:00:00Z","body":null}]}
            """
        let found = try GitHubJSON.search(Data(json.utf8), me: "me")
        #expect(found.isPartial)
        #expect(found.subjects.map(\.key.description) == ["acme/web#12", "acme/web#13"])
        #expect(found.subjects.map(\.isPull) == [true, false])
        #expect(found.subjects.map(\.mentionsMe) == [true, false])
        #expect(found.subjects[1].author.login == "ghost")
    }

    @Test func reviews() throws {
        func review(_ id: Int, _ login: String, _ state: String, _ body: String, _ time: String?) -> String {
            let at = time.map { ",\"submitted_at\":\"\($0)\"" } ?? ""
            return #"{"id":\#(id),"user":{"login":"\#(login)"},"body":"\#(body)","state":"\#(state)","html_url":"https://g/\#(id)"\#(at)}"#
        }
        let json = "[" + [
            review(1, "Me", "APPROVED", "", "2026-12-01T10:00:00Z"), review(2, "me", "PENDING", "", nil),
            review(3, "dana", "COMMENTED", "", "2026-12-01T10:00:00Z"), review(4, "dana", "COMMENTED", "hi @me", "2026-12-01T10:00:00Z"),
        ].joined(separator: ",") + "]"
        let (mine, others, notes) = try GitHubJSON.reviews(Data(json.utf8), me: "me")
        #expect(mine.map(\.verdict) == [.approved])
        #expect(others.map(\.id) == ["r3", "r4"])
        #expect(notes.map(\.id) == ["r4"], "a review without text only carries line comments, which are read on their own")
        #expect(notes[0].mentionsMe)
    }

    @Test func inbox() throws {
        func item(_ number: Int, unread: Bool, kind: String = "pulls") -> String {
            #"{"unread":\#(unread),"last_read_at":"2026-12-01T10:00:00Z","subject":{"url":"https://api.github.com/repos/acme/web/\#(kind)/\#(number)"},"repository":{"full_name":"acme/web"}}"#
        }
        let json = "[\(item(1, unread: false)),\(item(2, unread: true)),\(item(3, unread: false, kind: "commits"))]"
        #expect(try Array(GitHubJSON.readTimes(Data(json.utf8)).keys) == [Key("acme/web", 1)])
    }

    @Test func pullsFromForksHaveNoHead() throws {
        let json = #"[{"number":1,"base":{"ref":"main","repo":{"full_name":"a/b"}},"head":{"ref":"x","repo":{"full_name":"a/b"}}},{"number":2,"base":{"ref":"main","repo":{"full_name":"a/b"}},"head":{"ref":"y","repo":null}}]"#
        #expect(try GitHubJSON.pulls(Data(json.utf8)) == [PullRef(1, base: "main", head: "x"), PullRef(2, base: "main", head: nil)])
    }

    @Test func gitHubNumbersItsStacks() throws {
        let json = #"[{"number":1,"stack":{"id":9,"number":7,"position":1,"size":2},"base":{"ref":"main","repo":null},"head":{"ref":"x","repo":null}},{"number":2,"stack":null,"base":{"ref":"x","repo":null},"head":{"ref":"y","repo":null}}]"#
        #expect(try GitHubJSON.pulls(Data(json.utf8)).map(\.stack) == [7, nil])
    }
}

@Suite struct LimitRules {
    private let now = Date(timeIntervalSince1970: 1000)

    @Test func waitsAsLongAsGitHubSays() {
        #expect(Limits(headers: ["retry-after": "30"]).blockedUntil(status: 403, now: now) == Date(timeIntervalSince1970: 1030))
        #expect(Limits(headers: ["x-ratelimit-remaining": "0", "x-ratelimit-reset": "1200"]).blockedUntil(status: 403, now: now) == Date(timeIntervalSince1970: 1200))
        #expect(Limits(headers: [:]).blockedUntil(status: 429, now: now) == Date(timeIntervalSince1970: 1060))
    }

    @Test func aMissingPermissionIsNoLimit() {
        #expect(Limits(headers: ["x-ratelimit-remaining": "40"]).blockedUntil(status: 403, now: now) == nil)
    }

    @Test func lowMeansATenthOfTheHour() {
        #expect(Limits(headers: ["x-ratelimit-remaining": "400", "x-ratelimit-limit": "5000"]).isLow)
        #expect(!Limits(headers: ["x-ratelimit-remaining": "2", "x-ratelimit-limit": "30"]).isLow)
    }
}

@Suite struct IntervalRules {
    private let now = Date(timeIntervalSince1970: 1000)

    @Test func thirtySecondsUnlessChosen() {
        #expect(Interval.standard.seconds == 30)
        #expect(Interval.allCases.map(\.name) == ["30 seconds", "1 minute", "2 minutes", "5 minutes"])
        #expect(Interval.allCases.allSatisfy { $0.seconds >= 30 })
    }

    @Test func aLowLimitTakesTheSlowerPace() {
        #expect(Interval.halfMinute.delay(isLow: false) == 30)
        #expect(Interval.halfMinute.delay(isLow: true) == Pace.slow)
        #expect(Interval.fiveMinutes.delay(isLow: false) == 300)
        #expect(Interval.fiveMinutes.delay(isLow: true) == 300)
    }

    /// After a good check, one failure tries again soon instead of calling the list old. A long interval is no failure.
    @Test func aFailureRightAfterTheIntervalIsNoNewsYet() {
        #expect(Interval.halfMinute.isRecent(now - 60, now: now))
        #expect(!Interval.halfMinute.isRecent(now - 80, now: now))
        #expect(Interval.fiveMinutes.isRecent(now - 310, now: now))
        #expect(!Interval.fiveMinutes.isRecent(now - 400, now: now))
        #expect(!Interval.minute.isRecent(nil, now: now))
    }
}

/// Rule 2 in SECURITY.md: the token goes only to api.github.com.
@Suite struct TheToken {
    @Test(arguments: [
        ("/user", "https://api.github.com/user"),
        ("/repos/acme/web/pulls?per_page=100", "https://api.github.com/repos/acme/web/pulls?per_page=100"),
        ("https://api.github.com/repositories/1/pulls?page=2", "https://api.github.com/repositories/1/pulls?page=2"),
    ])
    func goesToTheAPI(_ path: String, _ address: String) { #expect(GitHubAPI.url(path)?.absoluteString == address) }

    @Test(arguments: [
        "https://github.com/acme/web", "https://uploads.github.com/x", "https://api.github.com.evil.com/user", "https://evil.com/api.github.com/user",
        "https://api.github.com@evil.com/user", "https://api.github.com:443@evil.com/user", "http://api.github.com/user", "https://evil.com",
        ".evil.com/user", "@evil.com/user", ":443@evil.com/user", "HTTPS://evil.com/user",
    ])
    func goesNowhereElse(_ path: String) { #expect(GitHubAPI.url(path) == nil) }

    @Test func onlyInItsHeader() throws {
        let url = try #require(GitHubAPI.url("/user"))
        let request = GitHubAPI.request(url, token: "test-token", tag: "\"abc\"")
        #expect(request.url == url)
        #expect(request.allHTTPHeaderFields == ["Authorization": "Bearer test-token", "If-None-Match": "\"abc\""])
        #expect(GitHubAPI.request(url, token: "test-token", tag: nil).allHTTPHeaderFields == ["Authorization": "Bearer test-token"])
    }
}

/// Rule 3 in SECURITY.md: assist lite only reads from GitHub.
@Suite struct OnlyReading {
    @Test(arguments: ["\"abc\"", nil])
    func aPlainGet(_ tag: String?) throws {
        let request = GitHubAPI.request(try #require(GitHubAPI.url("/notifications")), token: "test-token", tag: tag)
        #expect(request.httpMethod == "GET")
        #expect(request.httpBody == nil)
        #expect(request.httpBodyStream == nil)
    }
}

/// Rule 4 in SECURITY.md: assist lite contacts only GitHub. Profile pictures come from *.githubusercontent.com.
@Suite struct OnlyGitHub {
    @Test(arguments: ["https://avatars.githubusercontent.com/u/1?v=4", "https://avatars.githubusercontent.com/octocat"])
    func pictures(_ address: String) throws { #expect(isAvatar(try #require(URL(string: address)))) }

    @Test(arguments: [
        "http://avatars.githubusercontent.com/u/1", "https://githubusercontent.com/u/1", "https://evilgithubusercontent.com/u/1",
        "https://avatars.githubusercontent.com.evil.com/u/1", "https://avatars.githubusercontent.com@evil.com/u/1",
        "https://evil.com/avatars.githubusercontent.com/u/1", "https://evil.com/?.githubusercontent.com", "ftp://avatars.githubusercontent.com/u/1",
    ])
    func noOtherPictures(_ address: String) throws { #expect(!isAvatar(try #require(URL(string: address)))) }
}
