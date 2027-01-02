import Foundation
import Testing
@testable import CodyncKit

private let home = #"{"id":"network","name":"home","computer":"desk","role":"owner","canInvite":true,"canRecover":false,"connector":"public","computers":[{"name":"desk","role":"owner","me":true,"online":true,"agents":[{"id":"reviewer","name":"Reviewer"}],"canRemove":false,"canPromote":false},{"name":"laptop","role":"overlord","me":false,"online":false,"agents":[{"id":"lead","name":"Lead"}],"canRemove":true,"canPromote":true}],"rules":[{"fromComputer":"laptop","fromAgent":"lead","toAgent":"reviewer","access":"allow"},{"fromComputer":"laptop","fromAgent":"*","toAgent":"*","access":"deny"},{"fromComputer":"*","fromAgent":"*","toAgent":"coder","access":"later"}]}"#
private let work = #"{"id":"network-1a2b","name":"work","computer":"desk","role":"member","computers":[],"rules":[]}"#

@Test func decodesEveryNetworkAndItsEvent() throws {
    let view = #"{"joined":true,"networks":[\#(home),\#(work)],"assistants":true,"assistantsAvailable":true}"#
    let decoded = try JSONDecoder().decode(NetworkView.self, from: Data(view.utf8))
    #expect(decoded.joined && decoded.hasContent)
    #expect(decoded.networks?.map(\.name) == ["home", "work"])
    let first = try #require(decoded.networks?.first)
    #expect(first.role == .owner && first.computer == "desk")
    #expect(first.computers?.map(\.name) == ["desk", "laptop"])
    #expect(first.computers?.last?.role == .member, "an unknown role reads as a member")
    #expect(first.rules?.last?.access == .deny, "an unknown access reads as a refusal")

    guard case let .network(event) = HostClient.parseEvent(Data(#"{"type":"network","network":\#(view)}"#.utf8)) else {
        Issue.record("network event"); return
    }
    #expect(event == decoded)
    // Outside a network: shown only while cloud assistants can reach this computer and are on.
    let alone = { (json: String) in try JSONDecoder().decode(NetworkView.self, from: Data(json.utf8)) }
    #expect(try !alone(#"{"joined":false,"networks":[],"assistants":false,"assistantsAvailable":true}"#).hasContent)
    #expect(try !alone(#"{"joined":false,"assistants":true,"assistantsAvailable":false}"#).hasContent, "not in an account")
    #expect(try alone(#"{"joined":false,"assistants":true,"assistantsAvailable":true}"#).hasContent)
    // A network event this app can't read is skipped, never a rewind.
    #expect(HostClient.parseEvent(Data(#"{"type":"network","network":{"joined":"yes"}}"#.utf8)) == nil)
}

@Test func rulesReadWithTheBotsNames() throws {
    let network = try JSONDecoder().decode(NetworkView.Network.self, from: Data(home.utf8))
    let texts = (network.rules ?? []).map { network.text(of: $0) }
    #expect(texts == [
        "Allow: Lead on laptop → Reviewer",
        "Deny: any bot on laptop → any bot here",
        "Deny: any bot on any computer → coder",
    ])
    let only = NetworkView.Rule(fromComputer: "*", fromAgent: "lead", toAgent: "*", access: .deny)
    #expect(network.text(of: only) == "Deny: lead on any computer → any bot here", "never wider than it is")
    // The ceilings read as what they are.
    let level = { (access: NetworkView.Rule.Access) in
        network.text(of: NetworkView.Rule(fromComputer: "*", fromAgent: "*", toAgent: "*", access: access))
    }
    #expect(level(.auto) == "Auto: any bot on any computer → any bot here")
    #expect(level(.ask) == "Ask: any bot on any computer → any bot here")
    let ask = try JSONDecoder().decode(NetworkView.Rule.self, from: Data(#"{"fromComputer":"*","fromAgent":"*","toAgent":"*","access":"ask"}"#.utf8))
    #expect(ask.access == .ask)
}

@Test func aRuleSaysWhichOfItsPartsNamesNobodyNow() throws {
    let note = { (missing: String) in
        let json = #"{"fromComputer":"laptop","fromAgent":"lead","toAgent":"writer","access":"deny"\#(missing)}"#
        return try JSONDecoder().decode(NetworkView.Rule.self, from: Data(json.utf8)).note
    }
    #expect(try note(#","missing":"fromComputer""#) == "No effect: laptop isn't in this network.")
    #expect(try note(#","missing":"toAgent""#) == "No effect: no bot here is called writer.")
    #expect(try note(#","missing":"fromAgent""#) == "laptop offers no bot called lead.")
    #expect(try note("") == nil)
    #expect(try note(#","missing":"later""#) == nil, "a part this app doesn't know says nothing")
}

@Test func theRulesFooterSaysWhatAComputerNoRuleMatchesGets() throws {
    let network = { (json: String) in try JSONDecoder().decode(NetworkView.Network.self, from: Data(json.utf8)) }
    #expect(try network(#"{"id":"n","name":"home","defaultAccess":"auto"}"#).rulesFooter(listed: false).contains("gets Auto"))
    // A host before the default sends none, and lets such a computer in.
    #expect(try network(#"{"id":"n","name":"home","defaultAccess":"deny"}"#).rulesFooter(listed: false).contains("gets Deny"))
    #expect(try network(#"{"id":"n","name":"home"}"#).rulesFooter(listed: false).contains("every computer in the network may message"))
}

@Test func botsSayWhetherTheNetworkAndCloudAssistantsReachThem() throws {
    let bot = { (extra: String) in
        try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Reviewer","backend":"claude","cwd":"/tmp"\#(extra)}"#.utf8))
    }
    let old = try bot("")
    #expect(old.offeredToNetwork == nil && old.reachableByAssistants == nil, "an older host has no switches")
    let new = try bot(#","offeredToNetwork":false,"reachableByAssistants":true"#)
    let draft = BotDraft(new)
    #expect(draft.offeredToNetwork == false && draft.reachableByAssistants == true)
    let sent = try JSONSerialization.jsonObject(with: JSONEncoder().encode(BotDraft(old))) as? [String: Any]
    #expect(sent?["offeredToNetwork"] == nil, "nothing to send to a host without it")
}

@Test func cloudAssistantsReadWhatTheHostSays() throws {
    let view = #"{"joined":false,"cloudAssistants":[{"clientId":"https://chatgpt.com/c.json","address":"chatgpt","label":"ChatGPT","domain":"chatgpt.com","lastSeenAt":1,"unread":3},{"clientId":"zUoJne5k","address":"assistant","label":"Cloud assistant","domain":null}]}"#
    let decoded = try JSONDecoder().decode(NetworkView.self, from: Data(view.utf8))
    #expect(decoded.hasContent, "the account's assistant apps alone are worth showing")
    let assistants = try #require(decoded.cloudAssistants)
    #expect(assistants.map(\.detail) == ["chatgpt@cloud · chatgpt.com", "assistant@cloud"])
    #expect(assistants.map(\.unread) == [3, nil], "a host before mailboxes sends no count")
    #expect(try !JSONDecoder().decode(NetworkView.self, from: Data(#"{"joined":false,"cloudAssistants":[]}"#.utf8)).hasContent)
}

@Test func sessionsReadWhatTheHostSays() throws {
    let view = #"{"joined":false,"sessions":[{"address":"billing-claude","title":"Fix refunds","kind":"claude-code","registry":"claude-acp","tier":"pull","state":"working","runs":true,"older":false,"seen":1},{"address":"infra-codex","kind":"someday","tier":"later","seen":0,"older":true,"later":1}]}"#
    let decoded = try JSONDecoder().decode(NetworkView.self, from: Data(view.utf8))
    #expect(decoded.hasContent, "sessions alone are worth showing")
    let sessions = try #require(decoded.sessions)
    #expect(sessions.map(\.older) == [false, true] && sessions.first?.runs == true)
    #expect(sessions.first?.stateTitle == "Working" && sessions.last?.stateTitle == nil)
    #expect(sessions.last?.tierTitle == nil, "a tier this app doesn't know shows nothing")
}

@Test func accessRulesReadWhatTheHostSaysAndSkipWhatTheyCant() throws {
    let all = #"["deny","read","ask","auto","allow"]"#
    let view = #"""
    {"joined":true,"accessRules":[
    {"kind":"cloud","levels":\#(all),"rows":[
    {"from":"cloud:abc","to":"reviewer","access":"read","levels":\#(all),"label":"chatgpt@cloud","toLabel":"Reviewer"},
    {"from":"cloud:*","to":"*","access":"auto","levels":\#(all),"label":null,"toLabel":null},
    {"from":"cloud:x","to":"*","access":"root"},
    {"to":"*","access":"auto"}]},
    {"kind":"session","levels":\#(all),"rows":[{"from":"session:*","to":"*","access":"auto","levels":\#(all)}]},
    {"kind":"app","levels":\#(all),"rows":[{"from":"app:k1","to":"*","access":"allow","levels":\#(all),"label":"Laptop agent"},{"from":"app:k2","to":"*","access":"ask"}]},
    {"kind":"someday","rows":[]},
    {"kind":"computer","network":"n1","name":"home","levels":["deny","ask","auto","allow"],"defaultAccess":"auto","rows":[
    {"from":"lead@laptop","to":"billing-claude","access":"allow","network":"n1","levels":["deny","allow"]},
    {"from":"*","to":"*","access":"auto","network":"n1","levels":["deny","ask","auto","allow"]}]}]}
    """#
    let groups = try #require(JSONDecoder().decode(NetworkView.self, from: Data(view.utf8)).accessRules?.groups)
    #expect(groups.map(\.kind) == [.cloud, .session, .app, .computer], "a kind this app doesn't know is skipped")
    let cloud = groups[0].rows
    #expect(cloud.count == 3, "a row it can't read is left out, not the view")
    #expect(cloud.map(\.text) == ["chatgpt@cloud → Reviewer", "Any assistant → any bot", "x → any bot"])
    #expect(cloud.map(\.levelTitle) == ["Read only", "Auto", "Deny"], "an unknown level reads as Deny")
    #expect(groups[1].rows.map(\.text) == ["Any session → any bot"])
    #expect(groups[2].rows.map(\.text) == ["Laptop agent → any bot", "k2 → any bot"])
    #expect(groups[2].rows.map(\.levelTitle) == ["Allow", "Ask for every request"])
    #expect(groups[3].network == "n1" && groups[3].rows.map(\.levelTitle) == ["Delivered", "Auto"], "a mailbox row's allow says delivered")
    let rules = try #require(JSONDecoder().decode(NetworkView.self, from: Data(view.utf8)).accessRules)
    #expect(rules.listedRows.count == 6, "the cloud, session and app rows in one card; the network's are in its own")
    #expect(rules.hasRules)
    // Only the catch-alls at their defaults: nothing the user set, so the page needn't show for them.
    let defaults = #"{"joined":false,"accessRules":[{"kind":"cloud","rows":[{"from":"cloud:*","to":"*","access":"deny","default":true}]},{"kind":"session","rows":[{"from":"session:*","to":"*","access":"auto","default":true}]}]}"#
    let plain = try JSONDecoder().decode(NetworkView.self, from: Data(defaults.utf8))
    #expect(!plain.hasContent)
    let denied = defaults.replacingOccurrences(of: #"[{"from":"cloud:*""#, with: #"[{"from":"cloud:*","to":"b1","access":"deny"},{"from":"cloud:*""#)
    #expect(try JSONDecoder().decode(NetworkView.self, from: Data(denied.utf8)).hasContent, "a bot's deny row alone shows the page")
    // An older host sends none; a table that isn't one never drops the view.
    #expect(try JSONDecoder().decode(NetworkView.self, from: Data(#"{"joined":false}"#.utf8)).accessRules == nil)
    #expect(try JSONDecoder().decode(NetworkView.self, from: Data(#"{"joined":false,"accessRules":7}"#.utf8)).accessRules?.groups == [])
}

@Test func theComputersSessionWakeLimitReadsWhenTheHostHasIt() throws {
    let view = { (json: String) in try JSONDecoder().decode(NetworkView.self, from: Data(json.utf8)) }
    #expect(try view(#"{"joined":false}"#).sessionWakes == nil, "an older host: no row")
    #expect(try view(#"{"joined":false,"sessionWakes":{"on":true,"at":6}}"#).sessionWakes == Limit(on: true, at: 6))
}

@Test func aRuleFromOneAppToAnotherNamesBothAndSaysSo() throws {
    let view = #"{"joined":false,"accessRules":[{"kind":"app","targets":[{"id":"app:z","label":"Zed"}],"rows":[{"from":"app:z","to":"app:c","access":"ask","label":"Zed","toLabel":"Cursor","toKind":"app"},{"from":"app:z","to":"b1","access":"ask","label":"Zed","toLabel":"Cursor"}]}]}"#
    let rows = try #require(JSONDecoder().decode(NetworkView.self, from: Data(view.utf8)).accessRules?.listedRows)
    #expect(rows.map(\.text) == ["Zed → Cursor", "Zed → Cursor"])
    #expect(rows.map(\.goesToApp) == [true, false])
}

@Test func theDefaultsComeAfterTheRulesAndSayTheLevelTheyComeWith() throws {
    let view = #"{"joined":true,"networks":[{"id":"n1","name":"home"}],"accessRules":[{"kind":"cloud","rows":[{"from":"cloud:*","to":"*","access":"auto","defaultLevel":"deny"}]},{"kind":"app","targets":[{"id":"app:z","label":"Zed"},{"id":"app:c","label":"Cursor"}],"rows":[{"from":"app:z","to":"*","access":"ask","label":"Zed"},{"from":"app:c","to":"*","access":"auto","label":"Cursor","inherited":true},{"from":"app:*","to":"app:*","access":"allow","toKind":"app","default":true,"defaultLevel":"allow"},{"from":"app:*","to":"*","access":"auto","default":true,"defaultLevel":"auto"}]},{"kind":"computer","network":"n1","rows":[],"defaultAccess":"ask","defaultLevel":"auto"},{"kind":"local","rows":[],"access":"allow","defaultLevel":"allow","detail":"What it covers."}]}"#
    let network = try JSONDecoder().decode(NetworkView.self, from: Data(view.utf8))
    let rules = try #require(network.accessRules)
    #expect(
        rules.listedRows.map(\.text) == ["Zed → any bot", "Any assistant → any bot", "Any app → Any app", "Any app → any bot"],
        "an app that follows the default isn't listed")
    #expect(rules.listedRows.map(\.defaultNote) == [nil, "Default: Deny", "Default", "Default"])
    #expect(rules.listedRows.map(\.levelTitle) == ["Ask for every request", "Auto", "As the sending app", "Auto"])
    #expect(rules.local?.note == "Default" && rules.local?.detail == "What it covers.")
    #expect(rules.networkDefault("n1")?.note == "Default: Auto" && rules.networkDefault("n2") == nil)
    #expect(network.networks?.first?.rulesFooter(listed: true).contains("no rule matches") == false, "the row says it")
    // One app alone sends to no other.
    let one = view.replacingOccurrences(of: #",{"id":"app:c","label":"Cursor"}"#, with: "")
    #expect(try JSONDecoder().decode(NetworkView.self, from: Data(one.utf8)).accessRules?.listedRows.count == 3)
}
