import Foundation
import Testing
@testable import CodyncKit

private let folders: [BotSandbox.Folder] = [
    .init(path: "/bots/b", kind: "own"), .init(path: "/code/app", kind: "project"), .init(path: "/code/lib", kind: "added"),
]

private extension BotSandbox {
    var open: [Holder] { choices(agent: "Claude Code").filter { !$0.disabled }.map(\.id) }
    func caption(_ id: Holder) -> String? { choices(agent: "Claude Code").first { $0.id == id }?.caption.text }
}

@Test func aBotsSandboxDecodesAndAnOlderHostsBotHasNone() throws {
    let bot = try JSONDecoder().decode(Bot.self, from: Data("""
    {"id":"b","sandbox":{"hold":"codync","isolateApps":false,"inEffect":"agent","own":{"state":"on","by":"mode"},
      "unavailable":{"reason":"computer","text":"no kernel"},"appsUnavailable":"no kernel",
      "folders":[{"path":"/code/lib","kind":"added","refused":"gone"}]}}
    """.utf8))
    let sandbox = try #require(bot.sandbox)
    #expect(sandbox.hold == .codync && sandbox.inEffect == .agent && !sandbox.isolateApps)
    #expect(sandbox.own == .init(state: "on", by: "mode") && sandbox.unavailable?.text == "no kernel")
    #expect(sandbox.folders == [.init(path: "/code/lib", kind: "added", refused: "gone")] && sandbox.added == ["/code/lib"])
    #expect(try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","sandbox":null}"#.utf8)).sandbox == nil)
}

@Test func aChangeSendsOnlyWhatChanged() throws {
    let sent = String(decoding: try JSONEncoder().encode(SandboxChange(isolateApps: false)), as: UTF8.self)
    #expect(sent == #"{"isolateApps":false}"#)
}

@Test func offAndCodyncsCanBePickedAndTheAgentsOwnIsTurnedOnThere() {
    let sandbox = BotSandbox(own: .init(state: "off"), folders: folders)
    #expect(sandbox.open == [.off, .codync])
    #expect(sandbox.caption(.agent) == "Off. Turn it on in {agent} to use it.")
    #expect(BotSandbox().choices(agent: "goose").map(\.id) == [.off, .codync], "an agent without one")
    #expect(BotSandbox(own: .init(state: "unknown")).open == [.off, .codync], "unread settings don't close Codync's")
}

@Test func whileTheAgentsOwnIsOnNothingElseCanBePicked() throws {
    var sandbox = BotSandbox(inEffect: .agent, own: .init(state: "on", by: "settings"))
    #expect(sandbox.open == [.agent])
    #expect(sandbox.caption(.codync) == "Turn off {agent}'s own sandbox in its settings first.")
    sandbox.hold = .codync
    #expect(try #require(sandbox.caption(.codync)).hasPrefix("Used again once"), "the choice is kept")
    sandbox = BotSandbox(inEffect: .agent, own: .init(state: "on", by: "mode"))
    #expect(try #require(sandbox.caption(.codync)).hasPrefix("Change this bot's mode first"))
}

@Test func whereItCantHoldTheBotCodyncsCantBePickedButOnePickedBeforeStays() {
    var sandbox = BotSandbox(unavailable: .init(reason: "computer", text: "no kernel support"))
    #expect(sandbox.open == [.off])
    #expect(sandbox.choices(agent: "x")[1].caption.values == ["reason": "no kernel support"])
    (sandbox.hold, sandbox.inEffect) = (.codync, .codync)
    #expect(sandbox.open == [.off, .codync])
}

@Test func theAppsSwitchIsLockedOnOnlyWhileCodyncsSandboxHoldsTheBot() {
    #expect(BotSandbox().appsIsolated && !BotSandbox().appsLocked)
    let off = BotSandbox(isolateApps: false)
    #expect(!off.appsIsolated && off.appsCaption.text.contains("Codync's sign-in files"))
    let held = BotSandbox(hold: .codync, isolateApps: false, inEffect: .codync)
    #expect(held.appsIsolated && held.appsLocked)
    let agents = BotSandbox(hold: .codync, isolateApps: false, inEffect: .agent)
    #expect(!agents.appsIsolated && !agents.appsLocked, "back to the user's own value")
    #expect(BotSandbox(appsUnavailable: "no").appsCaption.text.contains("ask before every action"))
}

@Test func aBotsNetworkDecodesAndAnOlderHostsHasNone() throws {
    let bot = try JSONDecoder().decode(Bot.self, from: Data("""
    {"id":"b","sandbox":{"hold":"codync","isolateApps":true,"inEffect":"codync","folders":[],"network":"modelOnly",
      "domains":["*.example.com"],"localPorts":[11434],"networkUnavailable":null}}
    """.utf8))
    let sandbox = try #require(bot.sandbox)
    #expect(sandbox.network == .modelOnly && sandbox.domains == ["*.example.com"] && sandbox.localPorts == [11434])
    #expect(BotSandbox().network == nil)
    let sent = String(decoding: try JSONEncoder().encode(SandboxChange(network: .allowlist)), as: UTF8.self)
    #expect(sent == #"{"network":"allowlist"}"#)
}

@Test func theNetworkPickerClosesWhereTheComputerCantLimitItUnlessTheBotIsLimitedAlready() {
    #expect(BotSandbox(network: .open).networkCaption.text == "It can connect anywhere." && BotSandbox(network: .open).networkPicks)
    var sandbox = BotSandbox(network: .open, networkUnavailable: "no namespaces")
    #expect(sandbox.networkCaption.values == ["reason": "no namespaces"] && !sandbox.networkPicks)
    sandbox.network = .modelOnly
    #expect(sandbox.networkPicks, "it can be let go")
}

@Test func onlyAPortTheHostTakesCanBeAdded() {
    #expect(["11434", " 3000 ", "80", "70000", "12ab", ""].map(BotSandbox.typedPort) == [11434, 3000, nil, nil, nil, nil])
}

@Test func aFolderTakenOutGoesAtOnceSoASecondChangeLeavesItOut() {
    let two = BotSandbox(folders: folders + [.init(path: "/code/api", kind: "added")])
    let first = two.whileSaving(SandboxChange(writable: two.added.filter { $0 != "/code/lib" }))
    #expect(first.added == ["/code/api"] && first.folders.count == 3)
    #expect(two.whileSaving(SandboxChange(writable: two.added + ["/code/new"])).folders == two.folders)
    let limited = BotSandbox(network: .allowlist, domains: ["a.com", "b.com"])
        .whileSaving(SandboxChange(domains: ["a.com", "c com"]))
    #expect(limited.domains == ["a.com"], "one the host may refuse doesn't show before it is checked")
    let held = BotSandbox(folders: folders).whileSaving(SandboxChange(hold: .codync))
    #expect(held.hold == .codync && held.inEffect == .codync)
    #expect(BotSandbox(inEffect: .agent).whileSaving(SandboxChange(hold: .codync, isolateApps: false)).inEffect == .agent)
}
