@testable import CodyncKit
import Foundation
import Testing

struct BrowserStateTests {
    private func browser(_ json: String) throws -> BrowserState { try JSONDecoder().decode(BrowserState.self, from: Data(json.utf8)) }

    @Test func `a takeover request belongs to its thread even on a blank page`() throws {
        let state = try browser(#"{"supported":true,"setup":{"state":"ready"},"open":[{"botId":"thread","site":null,"control":"bot","asks":true}]}"#)
        #expect(state.open?.first?.botId == "thread")
        #expect(state.open?.first?.asks == true)
    }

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

    @Test func `a browser event is heard, and one this app can't read is passed over`() {
        let ready = Data(#"{"type":"browser","browser":{"supported":true,"setup":{"state":"ready"}}}"#.utf8)
        guard case let .browser(state) = HostClient.parseEvent(ready) else { Issue.record("no browser event"); return }
        #expect(state.setup.state == "ready")
        #expect(HostClient.parseEvent(Data(#"{"type":"browser","browser":{"later":1}}"#.utf8)) == nil)
    }
}
