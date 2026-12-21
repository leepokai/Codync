import Foundation
import Testing
@testable import CodyncKit

@Test func disabledAndUninstalledAgentsStayHiddenDuringSearchUntilRevealed() throws {
    let json = [
        #"{"id":"ready","name":"Ready agent","available":true,"command":"ready","installHint":"","installed":true,"enabled":true}"#,
        #"{"id":"off","name":"Disabled agent","available":true,"command":"off","installHint":"","installed":true,"enabled":false}"#,
        #"{"id":"catalog","name":"Catalog agent","available":true,"command":"catalog","installHint":"","installed":false,"curated":true}"#
    ]
    let agents = try json.map { try JSONDecoder().decode(Backend.self, from: Data($0.utf8)) }
    #expect(Backend.visibleMarketplaceAgents(agents, query: "", showHidden: false).map(\.id) == ["ready"])
    #expect(Backend.visibleMarketplaceAgents(agents, query: "disabled", showHidden: false).isEmpty)
    #expect(Backend.visibleMarketplaceAgents(agents, query: "disabled", showHidden: true).map(\.id) == ["off"])
    #expect(Backend.visibleMarketplaceAgents(agents, query: "catalog", showHidden: false).isEmpty)
    #expect(Backend.visibleMarketplaceAgents(agents, query: "catalog", showHidden: true).map(\.id) == ["catalog"])
}
