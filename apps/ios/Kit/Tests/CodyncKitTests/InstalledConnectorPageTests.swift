import Foundation
import Testing
@testable import CodyncKit

private func connector(auth: String? = nil, keys: [String] = [], needsReconnect: Bool? = nil, health: ConnectorHealth? = nil) -> InstalledConnector {
    InstalledConnector(id: "c1", name: "Example", description: "Does things", kind: "remote", url: "https://example.com/mcp",
                       keys: keys, auth: auth, needsReconnect: needsReconnect, health: health)
}

private func details(_ json: String) throws -> ConnectorDetails {
    try JSONDecoder().decode(ConnectorDetails.self, from: Data(json.utf8))
}

private let refused = ConnectorHealth(state: .rejected, status: 401, error: "The server refused the saved key (401).", at: 1_700_000_000)

@Test func anOlderHostsConnectorListStillDecodes() throws {
    let json = #"{"id":"c1","name":"A","description":"","kind":"remote","keys":[]}"#
    let c = try JSONDecoder().decode(InstalledConnector.self, from: Data(json.utf8))
    #expect(c.needsReconnect == nil && c.health == nil && !c.needsReconnecting)
}

@Test func aHealthStateANewerHostAddsReadsAsFailed() throws {
    let json = #"{"id":"c1","name":"A","description":"","kind":"remote","keys":[],"needsReconnect":false,"health":{"state":"later","at":5}}"#
    let c = try JSONDecoder().decode(InstalledConnector.self, from: Data(json.utf8))
    #expect(c.health?.state == .failed)
}

@Test func theRowAsksForReconnectWhenTheKeyWasRefusedOrTheSignInEnded() {
    #expect(connector(needsReconnect: true).rowSubtitle == "Reconnect so bots can use it")
    #expect(connector(auth: "signedOut").needsReconnecting)
    #expect(connector(auth: "signedOut").rowSubtitle == "Reconnect so bots can use it")
    #expect(connector().rowSubtitle == "https://example.com/mcp")
}

@Test func reconnectSignsInTypesKeysOrChecksAgainFromTheList() {
    #expect(connector(auth: "signedOut").reconnectAction == .signIn)
    #expect(connector(keys: ["API_KEY"], needsReconnect: true).reconnectAction == .enterKeys)
    #expect(connector(needsReconnect: true).reconnectAction == .checkAgain)
}

@Test func thePagesReconnectFollowsHowItSignsIn() throws {
    let base = #""id":"c1","name":"A","source":"remote","keys":["Authorization"],"needsReconnect":true,"tools":[]"#
    #expect(try details("{\(base),\"signIn\":\"oauth\",\"auth\":\"signedOut\"}").reconnectAction == .signIn)
    #expect(try details("{\(base),\"signIn\":\"key\",\"auth\":\"none\"}").reconnectAction == .enterKeys)
    #expect(try details("{\(base),\"signIn\":\"none\",\"auth\":\"none\"}").reconnectAction == .checkAgain)
}

@Test func theConnectionCardSaysWhatBotsCanDoWithIt() throws {
    let refusedLines = ConnectionLines(installed: connector(keys: ["K"], needsReconnect: true, health: refused), details: nil, loading: true)
    #expect(refusedLines == ConnectionLines(head: "Needs reconnecting", detail: refused.error, reconnect: .enterKeys))

    let ended = ConnectionLines(installed: connector(auth: "signedOut"), details: nil, loading: false)
    #expect(ended.detail == "The sign-in ended. Reconnect so bots can use it." && ended.reconnect == .signIn)

    #expect(ConnectionLines(installed: connector(), details: nil, loading: true).head == "Checking…")

    let failedStart = try details(#"{"id":"c1","name":"A","source":"local","signIn":"none","keys":[],"needsReconnect":false,"tools":[],"error":"spawn failed"}"#)
    let problem = ConnectionLines(installed: connector(), details: failedStart, loading: false)
    #expect(problem.head == "Connection problem" && problem.detail == "spawn failed" && problem.reconnect == nil)

    let fine = try details(#"{"id":"c1","name":"A","source":"remote","signIn":"none","keys":[],"needsReconnect":false,"tools":[],"toolCount":0}"#)
    #expect(ConnectionLines(installed: connector(), details: fine, loading: false).head == "Connected")
}

@Test func aFailedDetailsRequestIsAProblemNotConnected() {
    let failed = ConnectionLines(installed: connector(), details: nil, loading: false, requestError: "timed out")
    #expect(failed == ConnectionLines(head: "Connection problem", detail: "timed out"))
    #expect(ConnectionLines(installed: connector(), details: nil, loading: true, requestError: "timed out").head == "Checking…")
    let refusedLines = ConnectionLines(installed: connector(keys: ["K"], needsReconnect: true), details: nil, loading: false, requestError: "timed out")
    #expect(refusedLines.head == "Needs reconnecting")
}

@Test func aReconnectSignInFinishesOnlyOnceTheRefusalIsCleared() {
    #expect(!connector(auth: "signedIn", needsReconnect: true).signInFinished)
    #expect(connector(auth: "signedIn", needsReconnect: false).signInFinished)
    #expect(connector(auth: "signedIn").signInFinished)
    #expect(!connector(auth: "signedOut", needsReconnect: false).signInFinished)
    #expect(!connector(auth: "none").signInFinished)
}

@Test func theSetupCardNamesTheInstallAndTheSignIn() throws {
    let d = try details(#"""
    {"id":"c1","name":"A","source":"registry","registryName":"io.example/a","signIn":"oauth","keys":[],"auth":"signedIn",
     "needsReconnect":false,"tools":[{"name":"search","description":"Finds"}],"toolCount":1}
    """#)
    #expect(d.sourceLabel == "MCP Registry" && d.signInLabel == "OAuth sign-in" && d.authLabel == "Signed in")
    #expect(d.tools.first?.name == "search" && d.toolCount == 1)
    let keyed = try details(#"{"id":"c1","name":"A","source":"composio","signIn":"key","keys":["K"],"needsReconnect":false,"tools":[]}"#)
    #expect(keyed.sourceLabel == "Through Composio" && keyed.signInLabel == "Saved keys" && keyed.authLabel == nil)
}

@Test func theLastErrorShowsEachMessageOnceWithWhenItWasRecorded() throws {
    #expect(LastError(installed: connector(), details: nil) == nil)
    let both = try details(#"{"id":"c1","name":"A","source":"remote","signIn":"key","keys":["K"],"needsReconnect":true,"tools":[],"error":"refused"}"#)
    let last = LastError(installed: connector(health: refused), details: both)
    #expect(last?.messages == [refused.error, "refused"].compactMap(\.self))
    #expect(last?.at == refused.date)
    #expect(LastError(installed: connector(health: refused), details: nil)?.messages.count == 1)
}
