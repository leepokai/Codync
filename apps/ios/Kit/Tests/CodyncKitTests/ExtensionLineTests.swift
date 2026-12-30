@testable import CodyncKit
import Foundation
import Testing

struct ExtensionLineTests {
    private func workflow(_ id: String, running: String? = nil) -> WorkflowSummary {
        WorkflowSummary(id: id, title: id, revision: 1, updatedAt: 0, running: running)
    }

    private func browsers(_ rows: String) throws -> [BrowserState.Open] {
        try JSONDecoder().decode([BrowserState.Open].self, from: Data("[\(rows)]".utf8))
    }

    @Test func `a run that waits for the user is said before how many workflows there are`() {
        #expect(ExtensionLine.workflows([]).text == L10n.tr("No workflows yet"))
        let running = ExtensionLine.workflows([workflow("a", running: "running"), workflow("b")])
        #expect(running == ExtensionLine("2"))
        let one = ExtensionLine.workflows([workflow("a", running: "approval"), workflow("b")])
        #expect(one.needsYou && one.text == L10n.fill(L10n.tr("{count} needs you"), ["count": "1"]))
        let two = ExtensionLine.workflows([workflow("a", running: "approval"), workflow("b", running: "approval")])
        #expect(two.needsYou && two.text == L10n.fill(L10n.tr("{count} need you"), ["count": "2"]))
    }

    @Test func `browsers are counted, and one that asks for the user is said first`() throws {
        #expect(ExtensionLine.browsers([]).text == L10n.tr("No open browsers"))
        let bot = #"{"botId":"a","site":"a.com","control":"bot","asks":false}"#
        #expect(try ExtensionLine.browsers(browsers(bot)) == ExtensionLine(L10n.fill(L10n.tr("{count} open"), ["count": "1"])))
        let asks = try ExtensionLine.browsers(browsers(bot + #",{"botId":"b","site":"b.com","control":"bot","asks":true}"#))
        #expect(asks.needsYou && asks.text == L10n.fill(L10n.tr("{count} needs you"), ["count": "1"]))
        #expect(try !ExtensionLine.browsers(browsers(#"{"botId":"b","control":"user","asks":true}"#)).needsYou)
    }

    @Test func `a computer in two networks counts once, and this one is online`() throws {
        let view = try JSONDecoder().decode(NetworkView.self, from: Data(#"""
        {"joined":true,"networks":[
          {"id":"1","name":"home","computers":[{"name":"laptop","role":"owner","me":true,"online":false},{"name":"desk","role":"member","me":false,"online":true}]},
          {"id":"2","name":"work","computers":[{"name":"laptop","role":"member","me":true,"online":false},{"name":"box","role":"member","me":false,"online":false}]}]}
        """#.utf8))
        #expect(ExtensionLine.network(view).text == L10n.fill(L10n.tr("{online} of {count} online"), ["online": "2", "count": "3"]))
        #expect(ExtensionLine.network(nil).text == L10n.tr("No network yet"))
    }

    @Test func `the marketplace says what is installed`() {
        #expect(ExtensionLine.marketplace(installed: 0).text == L10n.tr("Nothing installed"))
        #expect(ExtensionLine.marketplace(installed: 6).text == L10n.fill(L10n.tr("{count} installed"), ["count": "6"]))
    }
}
