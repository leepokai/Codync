import Foundation
import Testing
@testable import CodyncKit

@Test func modelCatalogDecodesAgentNamesAndIDs() throws {
    let data = Data(#"{"models":[{"id":"opus[1m]","name":"Agent model","description":"From the agent"}],"currentModelId":"opus[1m]"}"#.utf8)
    let catalog = try JSONDecoder().decode(AgentModels.self, from: data)
    #expect(catalog.models.first?.id == "opus[1m]")
    #expect(catalog.models.first?.name == "Agent model")
    #expect(catalog.currentModelId == "opus[1m]")
}

@Test func modelDefaultExplicitlyClearsSavedOverride() throws {
    var draft = BotDraft(name: "Example", cwd: "/tmp")
    draft.id = "bot-id"
    let data = try JSONEncoder().encode(BotUpdate(draft: draft))
    let body = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    #expect(body["model"] is NSNull)
    #expect(body["id"] as? String == "bot-id")
    #expect(body["name"] as? String == "Example")
    draft.model = "agent-model"
    let selected = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
    #expect(selected["model"] as? String == "agent-model")
}

@Test func modelOptionsDecodeAndRoundTripThroughDrafts() throws {
    let data = Data(#"{"models":[{"id":"grok-4.7","name":"Grok 4.7","options":[{"id":"fast","name":"Fast","default":"true","values":[{"id":"false","name":"Off"},{"id":"true","name":"On"}]}]},{"id":"old","name":"Old host"}]}"#.utf8)
    let catalog = try JSONDecoder().decode(AgentModels.self, from: data)
    #expect(catalog.models.first?.options?.first?.values.map(\.name) == ["Off", "On"])
    #expect(catalog.models.last?.options == nil)
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","modelOptions":{"fast":"false"}}"#.utf8))
    #expect(bot.modelOptions == ["fast": "false"])
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: BotDraft(bot)))) as? [String: Any])
    #expect(body["modelOptions"] as? [String: String] == ["fast": "false"])
}

@Test func modelCatalogReportsFastModeAndOlderHostsOmitIt() throws {
    let offered = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[],"fastMode":true}"#.utf8))
    #expect(offered.fastMode == true)
    let older = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[]}"#.utf8))
    #expect(older.fastMode == nil)
}

@Test func botFastModeReachesTheSettingsDraft() throws {
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","backend":"codex","fastMode":true}"#.utf8))
    #expect(bot.fastMode)
    let draft = BotDraft(bot)
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
    #expect(body["fastMode"] as? Bool == true)
    let older = try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b"}"#.utf8))
    #expect(!older.fastMode)
}

@Test func composerOffersFastModeUntilTheAgentSaysItHasNone() throws {
    func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }
    #expect(try bot(#"{"id":"b"}"#).fastModeShown)
    #expect(try !bot(#"{"id":"b","fastModeSupport":"unsupported"}"#).fastModeShown)
    #expect(try bot(#"{"id":"b","fastModeSupport":"offered"}"#).fastModeShown)
    #expect(try bot(#"{"id":"b","fastMode":true,"fastModeSupport":"unsupported"}"#).fastModeShown)
    #expect(try !bot(#"{"id":"g","kind":"group","fastModeSupport":"offered"}"#).fastModeShown)
    let refused = try bot(#"{"id":"b","fastMode":true,"fastModeSupport":"refused","fastModeIssue":"requires extra usage"}"#)
    #expect(refused.fastModeState == .refused)
    #expect(refused.fastModeRefusal?.contains("requires extra usage") == true)
}

@Test func settingsDraftTakesChangesMadeElsewhereAndKeepsItsOwnEdits() {
    var base = BotDraft(name: "Lead", avatarColor: "red", avatarShape: "blob")
    base.model = "sonnet"
    var draft = base
    draft.notify = false
    var fresh = base
    fresh.model = "opus"
    fresh.name = "Boss"
    var expected = fresh
    expected.notify = false
    #expect(draft.rebased(from: base, onto: fresh) == expected)
    // A field edited here stays, even when the host changed it too.
    draft.model = "haiku"
    #expect(draft.rebased(from: base, onto: fresh).model == "haiku")
}

@Test func modelListNamesTheSavedBotOnlyWhenItsPermissionsAreAskedFor() throws {
    func body(_ request: AgentModelsRequest) throws -> [String: Any] {
        try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(request)) as? [String: Any])
    }
    let profile = try body(AgentModelsRequest(backend: "gemini", loginProfile: "pro-7"))
    #expect(profile["backend"] as? String == "gemini")
    #expect(profile["loginProfile"] as? String == "pro-7")
    // The default login and a shared list send neither optional field, as older apps did.
    #expect(try body(AgentModelsRequest(backend: "gemini", loginProfile: nil)).keys.sorted() == ["backend"])
    let scoped = try body(AgentModelsRequest(backend: "antigravity", loginProfile: nil, botId: "bot-7"))
    #expect(scoped["botId"] as? String == "bot-7")
    #expect(scoped.keys.sorted() == ["backend", "botId"])
}

@Test func modelChoicesFoldTheAgentDefaultAndKeepAnUnlistedSelection() throws {
    let catalog = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[{"id":"default-id","name":"Default (recommended)"},{"id":"on-host","name":"Host model","options":[{"id":"effort","name":"Effort","values":[{"id":"low","name":"Low"}]}]}],"currentModelId":"on-host"}"#.utf8))
    let choices = AgentModels.choices(catalog, selection: "removed-model")
    #expect(choices.map(\.id) == ["", "on-host", "removed-model"])
    #expect(choices.first?.name == "Default (recommended)")
    let withoutDefault = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[{"id":"on-host","name":"Host model"}],"currentModelId":"on-host"}"#.utf8))
    #expect(AgentModels.choices(withoutDefault, selection: nil).first?.name == "Default · Host model")
    #expect(AgentModels.choices(nil, selection: nil).map(\.name) == ["Default"])
    // The agent's own default reads as Default, and Default shows no settings unless the agent gives it some.
    #expect(AgentModels.listValue(catalog, model: "default-id") == "")
    #expect(AgentModels.listValue(catalog, model: "on-host") == "on-host")
    #expect(AgentModels.settings(catalog, model: "on-host").map(\.id) == ["effort"])
    #expect(AgentModels.settings(withoutDefault, model: nil).isEmpty)
    #expect(AgentModels.selected(withoutDefault, model: nil)?.id == "on-host")
}

@Test func threadWithoutBotNamesItsWholeSetup() throws {
    let setup = ThreadSetup.plain(AgentLogin(backend: "claude", loginProfile: "work"), home: "/Users/me", model: nil, options: ["effort": "high"])
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(setup)) as? [String: Any])
    #expect(body["backend"] as? String == "claude")
    #expect(body["loginProfile"] as? String == "work")
    #expect(body["cwd"] as? String == "/Users/me")
    let model = try #require(body["model"] as? [String: Any])
    #expect(model["id"] == nil)
    #expect(model["options"] as? [String: String] == ["effort": "high"])
    #expect(body["approval"] as? [String: String] == ["mode": "auto"])
    let other = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(ThreadSetup.plain(AgentLogin(backend: "codex"), home: nil, model: "gpt", options: [:]))) as? [String: Any])
    #expect(other["loginProfile"] as? String == "")
    #expect((other["model"] as? [String: Any])?["id"] as? String == "gpt")
}

@Test func aModelListTheComputerReadIsHeardAndJunkIsPassedOver() throws {
    let event = HostClient.parseEvent(Data(#"{"type":"models","backend":"codex","loginProfile":null,"models":{"models":[{"id":"gpt","name":"GPT"}]}}"#.utf8))
    guard case let .models(backend, loginProfile, list)? = event else { Issue.record("no models event"); return }
    #expect(backend == "codex")
    #expect(loginProfile == nil)
    #expect(list.models.map(\.id) == ["gpt"])
    #expect(HostClient.parseEvent(Data(#"{"type":"models","loginProfile":null,"models":{"models":[]}}"#.utf8)) == nil)
    #expect(HostClient.parseEvent(Data(#"{"type":"models","backend":"codex"}"#.utf8)) == nil)
}

@Test func onlyARefreshAsksTheComputerToReadTheAgentAgain() throws {
    func body(_ refresh: Bool?) throws -> [String: Any] {
        let data = try JSONEncoder().encode(AgentModelsRequest(backend: "claude", loginProfile: nil, refresh: refresh))
        return try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }
    #expect(try body(true)["refresh"] as? Bool == true)
    #expect(try body(nil)["refresh"] == nil)
}

@Test func effortRestsOnTheChosenLevelElseTheAgentsOwnElseTheMiddle() throws {
    func option(_ json: String) throws -> AgentModels.Option { try JSONDecoder().decode(AgentModels.Option.self, from: Data(json.utf8)) }
    let effort = try option(#"{"id":"effort","name":"Effort","default":"medium","values":[{"id":"low","name":"Low"},{"id":"medium","name":"Medium"},{"id":"high","name":"High"}]}"#)
    #expect(effort.level("high") == 2)
    #expect(effort.restingLevel("high") == 2)
    #expect(effort.defaultLevel == 1)
    #expect(effort.restingLevel(nil) == 1)
    // A saved level the model no longer lists counts as no override.
    #expect(effort.level("xhigh") == nil)
    #expect(effort.restingLevel("xhigh") == 1)
    // A default the agent doesn't list: the knob rests on the middle level.
    let unlisted = try option(#"{"id":"effort","name":"Effort","default":"max","values":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}]}"#)
    #expect(unlisted.defaultLevel == nil)
    #expect(unlisted.restingLevel(nil) == 2)
    let single = try option(#"{"id":"effort","name":"Effort","values":[{"id":"only","name":"Only"}]}"#)
    #expect(single.restingLevel(nil) == 0)
}

@Test func aThreadWithABotSendsOnlyTheFolderAndModelPicked() throws {
    #expect(ThreadSetup.withBot(cwd: nil, model: nil) == nil)
    let setup = try #require(ThreadSetup.withBot(cwd: "/p/app", model: ThreadSetup.Model(id: "sonnet", options: ["effort": "high"])))
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(setup)) as? [String: Any])
    #expect(Set(body.keys) == ["cwd", "model"], "the bot's agent, login and approvals stay")
    #expect(body["cwd"] as? String == "/p/app")
    #expect((body["model"] as? [String: Any])?["options"] as? [String: String] == ["effort": "high"])
    let folderOnly = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(ThreadSetup.withBot(cwd: "/p/docs", model: nil))) as? [String: Any])
    #expect(Set(folderOnly.keys) == ["cwd"])
}

@Test func aThreadsRowNamesItsModelAndLogin() throws {
    let decode = { (json: String) in try JSONDecoder().decode(WorkTask.self, from: Data(json.utf8)) }
    let task = try decode(#"{"id":"t","title":"T","status":"working","model":{"id":"sonnet","options":{"effort":"high"}},"loginProfile":"work"}"#)
    #expect(task.model == ThreadSetup.Model(id: "sonnet", options: ["effort": "high"]))
    #expect(task.loginProfile == "work")
    let agentDefault = try decode(#"{"id":"t","title":"T","status":"working","model":{"id":null,"options":{}},"loginProfile":""}"#)
    #expect(agentDefault.model == ThreadSetup.Model(id: nil))
    #expect(agentDefault.loginProfile == nil)
    let older = try decode(#"{"id":"t","title":"T","status":"working"}"#)
    #expect(older.model == nil, "an older host says nothing of it")
}

@Test func pickingTheAgentsOwnEffortRemovesTheOverride() throws {
    func option(_ json: String) throws -> AgentModels.Option { try JSONDecoder().decode(AgentModels.Option.self, from: Data(json.utf8)) }
    let effort = try option(#"{"id":"effort","name":"Effort","default":"medium","values":[{"id":"low","name":"Low"},{"id":"medium","name":"Medium"},{"id":"high","name":"High"}]}"#)
    #expect(effort.selection(at: 0) == "low")
    #expect(effort.selection(at: 1) == nil)
    #expect(effort.selection(at: 2) == "high")
    // Without a listed level of its own, every level is saved, the middle one too.
    let unlisted = try option(#"{"id":"effort","name":"Effort","default":"max","values":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]}"#)
    #expect(unlisted.selection(at: 1) == "b")
}

@Test func aBotsNewThreadStartsOnItsThreadsAgent() throws {
    let json = #"{"id":"b","name":"Mika","backend":"claude","loginProfile":"work","model":"opus","modelOptions":{"effort":"high"}}"#
    var bot = try JSONDecoder().decode(Bot.self, from: Data(json.utf8))
    #expect(bot.threadsAgent == BotFallback(backend: "claude", loginProfile: "work", model: "opus", modelOptions: ["effort": "high"]))
    bot.threadAgent = BotFallback(backend: "codex", model: "gpt-5")
    #expect(bot.threadsAgent.login == AgentLogin(backend: "codex"), "Thread settings: the threads' agent")
    #expect(ThreadSetup.Model(of: bot.threadsAgent) == ThreadSetup.Model(id: "gpt-5"))
}

@Test func modelsOfSeveralProvidersListUnderTheirHeadings() throws {
    let data = Data(#"""
    {"models":[{"id":"auto","name":"Auto"},
     {"id":"or/gpt","name":"GPT-5.4","group":{"name":"OpenRouter","model":"GPT-5.4","label":"GPT-5.4 · OpenRouter"}},
     {"id":"or/glm","name":"GLM-5","group":{"name":"OpenRouter","model":"GLM-5","label":"GLM-5"}},
     {"id":"gpt","name":"GPT-5.4","group":{"name":"OpenAI","model":"GPT-5.4","label":"GPT-5.4 · OpenAI"}}],"currentModelId":"or/glm"}
    """#.utf8)
    let catalog = try JSONDecoder().decode(AgentModels.self, from: data)
    let choices = AgentModels.choices(catalog, selection: "gone")
    // A saved model the list lacks comes before the first provider.
    #expect(choices.map(\.id) == ["", "gone", "auto", "or/gpt", "or/glm", "gpt"])
    #expect(choices.map(\.name) == ["Default · GLM-5", "gone", "Auto", "GPT-5.4", "GLM-5", "GPT-5.4"])
    #expect(choices.last?.label == "GPT-5.4 · OpenAI")
    // The closed chip names the model as the desktop's does; an unlisted one by its id.
    #expect(["gpt", "or/glm", "auto", "gone"].map(catalog.chipName) == ["GPT-5.4 · OpenAI", "GLM-5", "Auto", "gone"])
    #expect(AgentModels.headings(choices) == ["or/gpt": "OpenRouter", "gpt": "OpenAI"])
    let found = choices.filter { $0.matches("openrouter") }
    #expect(found.map(\.id) == ["or/gpt", "or/glm"])
    let plain = try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[{"id":"a","name":"A"}]}"#.utf8))
    #expect(AgentModels.choices(plain, selection: "gone").map(\.id) == ["", "a", "gone"])
    #expect(AgentModels.headings(AgentModels.choices(plain, selection: nil)).isEmpty)
}

@Test func theModelChipNamesTheModelAndTheEffortItRunsAt() throws {
    let data = Data(#"""
    {"models":[
     {"id":"def","name":"Default (recommended)","options":[{"id":"effort","name":"Effort","default":"medium",
       "values":[{"id":"low","name":"Low"},{"id":"medium","name":"Medium"},{"id":"high","name":"High"}]}]},
     {"id":"deep","name":"Deep Model","options":[{"id":"effort","name":"Effort","default":"medium",
       "values":[{"id":"low","name":"Low"},{"id":"medium","name":"Medium"},{"id":"high","name":"High"}]}]},
     {"id":"plain","name":"Plain Model"}]}
    """#.utf8)
    let catalog = try JSONDecoder().decode(AgentModels.self, from: data)
    func chip(_ catalog: AgentModels?, _ model: String?, _ options: [String: String] = [:]) -> String {
        AgentModels.chipText(catalog, model: model, options: options, default: "Default")
    }
    #expect(chip(catalog, "deep", ["effort": "high"]) == "Deep Model · High")
    // No override, or a level the model no longer lists: the agent's own level.
    #expect(chip(catalog, "deep") == "Deep Model · Medium")
    #expect(chip(catalog, "deep", ["effort": "xhigh"]) == "Deep Model · Medium")
    #expect(chip(catalog, "plain") == "Plain Model")
    // The agent's default shows no settings unless the agent gives it some.
    #expect(chip(catalog, nil, ["effort": "low"]) == "Default")
    let withDefaults = AgentModels(models: catalog.models, currentModelId: nil, fastMode: nil, defaultModelOptions: true, modes: nil)
    #expect(chip(withDefaults, nil, ["effort": "low"]) == "Default · Low")
    // Before the list comes, the id.
    #expect(chip(nil, "deep", ["effort": "high"]) == "deep")
}
