import Foundation
import Testing
@testable import CodyncKit

private func catalog(_ json: String) throws -> AgentModels {
    try JSONDecoder().decode(AgentModels.self, from: Data(json.utf8))
}

private let codex = #"{"models":[],"modes":[{"id":"auto","name":"Auto review","description":"Only ask for actions detected as potentially unsafe"},{"id":"read-only","name":"Read-only"},{"id":"agent-full-access","name":"Full access"}]}"#
private let modeless = #"{"models":[],"modes":[{"id":"ask","name":"Ask me","description":"You'll get an approval card and a notification whenever the agent asks."},{"id":"approveAll","name":"Approve automatically","description":"Tool requests are approved automatically. Your agent's own settings still apply."}]}"#

@Test func newBotsStartInTheAgentsAutoMode() throws {
    let draft = BotDraft(name: "New")
    #expect(draft.mode == "auto")
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(draft)) as? [String: Any])
    #expect(body["mode"] as? String == "auto")
    #expect(body["permission"] == nil, "Codync's own approvals setting is gone")
}

@Test func theControlListsTheAgentsModesAsTheyCome() throws {
    let (all, selected) = ModeChoice.choices(mode: "auto", catalog: try catalog(codex))
    #expect(all.map(\.label) == ["Auto review", "Read-only", "Full access"])
    #expect(all.allSatisfy { $0.listed && !$0.codync })
    #expect((selected.id, selected.note) == ("auto", "Only ask for actions detected as potentially unsafe"))
    #expect(all.map(\.icon) == ["shield", "eye", "exclamationmark.shield"])
    // Antigravity's Turbo (its launch flag, offered under the id of a mode that never asks) warns the same way.
    let agy = #"{"models":[],"modes":[{"id":"auto","name":"Auto"},{"id":"bypassPermissions","name":"Turbo"}]}"#
    #expect(ModeChoice.choices(mode: "bypassPermissions", catalog: try catalog(agy)).selected.icon == "exclamationmark.shield")
}

@Test func anAgentWithoutModesOffersCodyncsTwo() throws {
    let list = try catalog(modeless)
    let (all, selected) = ModeChoice.choices(mode: "approveAll", catalog: list)
    #expect(all.map(\.id) == ["ask", "approveAll"])
    #expect(all.allSatisfy { $0.codync }, "Codync's own names are translated")
    #expect(selected.id == "approveAll")
    #expect(all.map(\.icon) == ["hand.raised", "checkmark.shield"])
    // Auto (a new bot's) on an agent without it, or no mode, works in its default: the listed Ask me.
    #expect(ModeChoice.choices(mode: "auto", catalog: list).selected == all[0])
    #expect(ModeChoice.choices(mode: nil, catalog: list).selected == all[0])
}

@Test func aBotNeverShowsAsMoreCarefulThanItIs() throws {
    let list = try catalog(codex)
    // Without a mode it works in the agent's default, and asks: an unlisted Ask me, which changes nothing.
    let unset = ModeChoice.choices(mode: nil, catalog: list)
    #expect(unset.all.map(\.label) == ["Auto review", "Read-only", "Full access", "Ask me"])
    #expect((unset.selected.label, unset.selected.listed, unset.selected.codync) == ("Ask me", false, true))
    // An unsupported id adds no row.
    let bypass = ModeChoice.choices(mode: "bypassPermissions", catalog: list)
    #expect(bypass.all.map(\.label) == ["Auto review", "Read-only", "Full access"])
    #expect((bypass.selected.label, bypass.selected.listed, bypass.selected.icon) == ("Not available", false, "shield"))
    // Codync's own the list lacks shows by its name, to translate.
    let own = ModeChoice.choices(mode: "approveAll", catalog: list).selected
    #expect((own.label, own.listed, own.codync) == ("Approve automatically", false, true))
    // An older host's agent without modes: Auto is its default, as no mode.
    let none = ModeChoice.choices(mode: "auto", catalog: try catalog(#"{"models":[],"modes":[]}"#))
    #expect(none.all.map(\.label) == ["Ask me"])
    #expect(!none.selected.listed)
}

@Test func whileTheListLoadsOnlyTheCurrentOneShows() {
    #expect(ModeChoice.choices(mode: "auto", catalog: nil).all.map(\.label) == ["Auto"])
    #expect(ModeChoice.choices(mode: nil, catalog: nil).all.map(\.label) == ["Ask me"])
    let plan = ModeChoice.choices(mode: "plan", catalog: nil)
    #expect((plan.all.map(\.label), plan.selected.codync, plan.selected.listed) == (["plan"], false, false))
    #expect(plan.selected.icon == "list.bullet.clipboard")
}

@Test func aModeTheListLacksGoesByTheAgentsNameOfItWhileAnotherWaits() throws {
    let custom = ModeChoice.choices(mode: "custom", catalog: try catalog(codex), name: "Custom")
    #expect((custom.selected.label, custom.selected.codync, custom.selected.listed) == ("Custom", false, false))
    #expect(ModeChoice.choices(mode: "auto", catalog: try catalog(codex), name: "x").selected.listed, "the list's own word")
    #expect(ModeChoice.choices(mode: "custom", catalog: nil, name: "Custom").selected.label == "Custom")
    #expect(ModeChoice.choices(mode: nil, catalog: nil, name: "x").selected.label == "Ask me")
}

@Test func anotherAgentKeepsThePickedMode() {
    // One that lacks it runs its stand-in, never Auto for it.
    var draft = BotDraft(name: "Bot")
    draft.mode = "plan"
    draft.setAgent(AgentLogin(backend: "codex"))
    #expect(draft.mode == "plan")
}
