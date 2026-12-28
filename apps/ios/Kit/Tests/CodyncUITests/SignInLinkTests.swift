@testable import CodyncUI
import Testing

struct SignInLinkTests {
    @Test func plainLinkOnItsOwnLine() {
        let out = "Browser didn't open? Use the url below to sign in:\r\n\r\nhttps://claude.ai/oauth/authorize?code=true&state=abc\r\n\r\nPaste code here if prompted > "
        #expect(SignInLink.find(in: out) == "https://claude.ai/oauth/authorize?code=true&state=abc")
    }

    @Test func linkBrokenOverLinesIsJoined() {
        let out = "Open this:\nhttps://example.com/oauth?client=12\n3456&scope=a%20b\n\nPaste code here > "
        #expect(SignInLink.find(in: out) == "https://example.com/oauth?client=123456&scope=a%20b")
    }

    @Test func colorsAndHyperlinksAreRead() {
        let colored = "\u{1B}[1mVisit\u{1B}[0m \u{1B}[36mhttps://github.com/login/device\u{1B}[39m and enter ABCD-1234"
        #expect(SignInLink.find(in: colored) == "https://github.com/login/device")
        let marked = "\u{1B}]8;;https://auth.example.com/long?x=1\u{07}click here\u{1B}]8;;\u{07}"
        #expect(SignInLink.find(in: marked) == "https://auth.example.com/long?x=1")
    }

    @Test func theLastLinkWinsAndNoneIsNil() {
        #expect(SignInLink.find(in: "https://old.example.com/a\nnow https://new.example.com/b ok") == "https://new.example.com/b")
        #expect(SignInLink.find(in: "Installing… done") == nil)
    }
}
