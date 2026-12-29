@testable import CodyncKit
import Foundation
import Testing

struct BrowserStateTests {
    private func browser(_ json: String) throws -> BrowserState { try JSONDecoder().decode(BrowserState.self, from: Data(json.utf8)) }

    @Test func `the switch says what turning it on brings, and why it can't be`() throws {
        let missing = try browser(#"{"supported":true,"setup":{"state":"missing"}}"#)
        #expect(missing.note.contains(L10n.tr("The first time, this computer downloads it (about 230 MB).")))
        #expect(missing.downloading == nil && missing.failure == nil)
        #expect(try !browser(#"{"supported":true,"setup":{"state":"ready"}}"#).note.contains("230"))
        #expect(try browser(#"{"supported":false,"setup":{"state":"missing"}}"#).note == L10n.tr("There's no browser for this kind of computer."))
    }

    @Test func `its download shows how far it is, and why it failed`() throws {
        #expect(try browser(#"{"supported":true,"setup":{"state":"downloading","percent":43}}"#).downloading == 43)
        let failed = try browser(#"{"supported":true,"setup":{"state":"failed","reason":"diskFull","text":"Full."}}"#)
        #expect(failed.failure == "Full." && failed.downloading == nil)
    }

    @Test func `the capsule says where the bot is, and who has the browser or is asked for`() throws {
        let open = { (rest: String) in try #require(try browser(#"{"supported":true,"setup":{"state":"ready"},"open":[{"botId":"b",\#(rest)}]}"#).open?.first) }
        #expect(try open(#""site":"example.com","control":"bot","asks":false"#).label == "example.com")
        let asks = try open(#""site":"example.com","control":"bot","asks":true"#)
        #expect(asks.needsYou && asks.label.contains(L10n.tr("Needs you")))
        let mine = try open(#""site":null,"control":"user","asks":true"#)
        #expect(!mine.needsYou && mine.label.contains(L10n.tr("Blank page")) && mine.label.contains(L10n.tr("You have it")))
    }

    @Test func `the view says who has the browser, also when the user took it over in another conversation`() {
        let notes = [BrowserState.Control.bot, .user, .elsewhere].map { $0.note("Pilot") }
        #expect(Set(notes).count == 3 && notes.allSatisfy { $0.contains("Pilot") })
        #expect(notes[2] == L10n.fill(L10n.tr("{name} is controlled elsewhere. Hand back there first or wait five minutes after leaving."), ["name": "Pilot"]))
    }

    @Test func `a frame brings the page's picture and its question`() throws {
        let frame = try JSONDecoder().decode(BrowserFrame.self, from: Data(#"{"open":true,"number":1798388104127,"control":"user","url":"https://a.b/","dialog":{"kind":"confirm","text":"Sure?"},"picture":{"jpeg":"AAEC","width":1280,"height":720}}"#.utf8))
        #expect(frame.picture?.jpeg == Data([0, 1, 2]) && frame.dialog?.text == "Sure?" && frame.control == .user)
        #expect(try JSONDecoder().decode(BrowserFrame.self, from: Data(#"{"open":false}"#.utf8)).number == nil)
    }

    @Test func `a browser event is heard, and one this app can't read is passed over`() {
        let ready = Data(#"{"type":"browser","browser":{"supported":true,"setup":{"state":"ready"}}}"#.utf8)
        guard case let .browser(state) = HostClient.parseEvent(ready) else { Issue.record("no browser event"); return }
        #expect(state.setup.state == "ready")
        #expect(HostClient.parseEvent(Data(#"{"type":"browser","browser":{"later":1}}"#.utf8)) == nil)
    }
}
