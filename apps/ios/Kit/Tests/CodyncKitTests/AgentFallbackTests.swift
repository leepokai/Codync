import Foundation
import Testing
@testable import CodyncKit

private func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }

private extension Bot {
    /// The banner as English reads it: the phrase with its names put in.
    func stepBanner(_ name: (AgentLogin, Bool) -> String) -> String? {
        stepBannerPhrase(name: name).map { L10n.fill($0.key, $0.values) }
    }
}

private func updateBody(_ draft: BotDraft) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(BotUpdate(draft: draft))) as? [String: Any])
}

@Test func botDecodesItsFallbacksAndWhereItRuns() throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let b = try bot("""
    {"id":"b","backend":"claude","fallbacks":[{"backend":"codex","model":"gpt-5.5","modelOptions":{"effort":"high"}},{"backend":"gemini","model":null}],
     "mode":"bypassPermissions","runningMode":"workspace","selfFallbacks":false,"agentStep":{"step":1,"agent":"codex","model":"gpt-5.5","since":1,"reason":"usageLimit"},
     "resting":[{"agent":"claude","until":\(soon),"reason":"usageLimit"},{"agent":"gemini","until":1,"reason":"signedOut"}]}
    """)
    #expect(b.fallbacks?.map(\.backend) == ["codex", "gemini"])
    #expect(b.fallbacks?.first?.modelOptions == ["effort": "high"])
    #expect(b.fallbacks?.last?.model == nil && b.fallbacks?.last?.modelOptions == [:])
    #expect(b.selfFallbacks == false)
    #expect(b.runningMode == "workspace" && b.mode == "bypassPermissions")
    #expect(b.agentStep?.agent == "codex" && b.agentStep?.reason == "usageLimit")
    #expect(b.rest(of: AgentLogin(backend: "claude"))?.line.hasPrefix("Usage resets ") == true)
    // A rest whose time has passed is over, whatever the host last said.
    #expect(b.rest(of: AgentLogin(backend: "gemini")) == nil)
    let draft = BotDraft(b)
    let body = try updateBody(draft)
    let sent = try #require(body["fallbacks"] as? [[String: Any]])
    #expect(sent.map { $0["backend"] as? String } == ["codex", "gemini"])
    #expect(sent.last?["modelOptions"] as? [String: String] == [:])
    #expect(body["selfFallbacks"] as? Bool == false)
}

@Test func olderHostsAndOddShapesStillDecode() throws {
    let older = try bot(#"{"id":"b"}"#)
    #expect(older.fallbacks == nil && older.selfFallbacks == nil && older.agentStep == nil && older.resting.isEmpty)
    // Nothing the host doesn't have is sent back.
    let body = try updateBody(BotDraft(older))
    #expect(body["fallbacks"] == nil && body["selfFallbacks"] == nil)
    // Nor Thread settings.
    #expect(older.threadAgent == nil && older.threadFallbacks == nil)
    #expect(body["threadAgent"] == nil && body["threadFallbacks"] == nil)
    // An agent it can't read leaves Thread settings unknown, so saving never turns it off.
    let unreadable = try bot(#"{"id":"b","threadAgent":{"model":7},"threadFallbacks":[]}"#)
    #expect(unreadable.threadAgent == nil && unreadable.threadFallbacks == nil)
    let odd = try bot(#"{"id":"b","fallbacks":"x","agentStep":{"step":"one"},"resting":[1]}"#)
    #expect(odd.fallbacks == nil && odd.agentStep == nil && odd.resting.isEmpty)
}

@Test func agentSwitchNoticesAndAddFallbackDecode() throws {
    func entry(_ data: String) throws -> Entry {
        try JSONDecoder().decode(Entry.self, from: Data(#"{"id":"e","seq":1,"botId":"b","rev":1,"kind":"notice","turn":1,"createdAt":0,"updatedAt":0,"data":\#(data)}"#.utf8))
    }
    let move = try entry(#"{"agentSwitch":{"fromName":"Claude · Opus","toName":"Claude · Sonnet","label":"Usage limit","reason":"usageLimit","resetsAt":5}}"#)
    #expect(move.data.agentSwitch?.switchNote?.contains(" · ") == true)
    let returned = try entry(#"{"agentSwitch":{"fromName":"Codex","toName":"Claude","label":"Switched back","back":true,"reason":"usageLimit","resetsAt":5}}"#)
    #expect(returned.data.agentSwitch?.switchNote == L10n.tr("Switched back"))
    let line = try entry(#"{"text":"Claude Code reached its usage limit (resets in 2 h). Codex carried on.","style":"info","agentSwitch":{"from":"claude","to":"codex","back":false,"reason":"usageLimit","resetsAt":5,"carried":"This turn so far"}}"#)
    #expect(line.isChat && line.data.agentSwitch?.to == "codex" && line.data.agentSwitch?.carried == "This turn so far")
    let back = try entry(#"{"text":"Back on Claude Code.","style":"info","agentSwitch":{"from":"codex","to":"claude","back":true,"reason":null,"resetsAt":null,"carried":null}}"#)
    #expect(back.data.agentSwitch?.back == true && back.data.agentSwitch?.carried == nil)
    // An older host's line has none of the fields of a switch the user made.
    #expect(back.data.agentSwitch?.manual == nil && back.data.agentSwitch?.state == nil && back.data.agentSwitch?.fromName == nil)
    let manual = try entry(#"{"text":"Context handoff pending: Claude Code → Codex (Work)","style":"info","agentSwitch":{"from":"claude","to":"codex","back":false,"reason":null,"resetsAt":null,"carried":null,"manual":true,"state":"pending","fromName":"Claude Code","toName":"Codex (Work)"}}"#)
    let change = try #require(manual.data.agentSwitch)
    #expect(change.manual == true && change.state == .pending && change.fromName == "Claude Code" && change.toName == "Codex (Work)")
    let same = try entry(#"{"text":"Same session: Claude Code → Claude Code (Work)","style":"info","agentSwitch":{"from":"claude","to":"claude","manual":true,"state":"switched","resumed":true}}"#)
    #expect(same.data.agentSwitch?.resumed == true && same.data.agentSwitch?.state == .switched)
    #expect(change.resumed == nil)
    #expect(try entry(#"{"text":"x","agentSwitch":{"manual":true,"state":"later"}}"#).data.agentSwitch?.state == nil)
    #expect(try entry(#"{"text":"x","agentSwitch":{"to":7,"newer":[1]}}"#).data.agentSwitch?.to == nil)
    #expect(try entry(#"{"text":"Usage limit","style":"error","addFallback":true}"#).data.addFallback == true)
}

@Test func choosingAFallbackAsTheAgentDropsItFromTheList() {
    var draft = BotDraft(name: "Lead")
    draft.fallbacks = [BotFallback(backend: "codex"), BotFallback(backend: "gemini")]
    draft.setAgent(AgentLogin(backend: "codex"))
    #expect(draft.backend == "codex" && draft.fallbacks?.map(\.backend) == ["gemini"])
    // A change made elsewhere (the bot set its own list) reaches an open form that didn't touch it.
    let base = draft
    var fresh = base
    fresh.fallbacks = [BotFallback(backend: "opencode")]
    var edited = draft
    edited.notify = false
    #expect(edited.rebased(from: base, onto: fresh).fallbacks == fresh.fallbacks)
}

@Test func threadSettingsStartTheThreadsOnTheBotsOwnAgentAndChainAndAnotherThreadsAgentDropsItsLoginFromTheirs() throws {
    let codex = BotFallback(backend: "codex")
    let draft = BotDraft(try bot(#"{"id":"b","backend":"claude","model":"opus","fallbacks":[{"backend":"codex","model":null}],"threadAgent":null,"threadFallbacks":[]}"#))
    #expect(draft.threadAgent == nil && draft.threadFallbacks == [])
    #expect(try updateBody(draft)["threadAgent"] is NSNull, "a host with Thread settings: off is sent as null")
    var on = draft
    on.setThreadSettings(true, backends: [])
    #expect(on.threadAgent == BotFallback(backend: "claude", model: "opus") && on.threadFallbacks == [codex])
    var moved = on
    moved.setThreadAgent(AgentLogin(backend: "codex"))
    #expect(moved.threadAgent == BotFallback(backend: "codex") && moved.threadFallbacks == [])
    var again = moved
    again.setThreadAgent(AgentLogin(backend: "codex"))
    #expect(again == moved)
    #expect(moved.fallbacks == [codex], "the chat's chain is its own")
    let body = try updateBody(moved)
    #expect((body["threadAgent"] as? [String: Any])?["backend"] as? String == "codex")
    #expect((body["threadFallbacks"] as? [Any])?.isEmpty == true)
    var off = moved
    off.setThreadSettings(false, backends: [])
    #expect(off.threadAgent == nil && off.threadFallbacks == [])
    let gemini = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"gemini","name":"Gemini","available":true,"command":"gemini","installHint":""}"#.utf8))
    var custom = draft
    custom.backend = "custom"
    custom.setThreadSettings(true, backends: [gemini])
    #expect(custom.threadAgent?.backend == "gemini" && custom.threadFallbacks == [], "the picker has no custom command")
}

@Test func aLoginOfTheChainPickedForTheBotOrItsThreadsLeavesTheChainAndAnotherLoginOfItsAgentKeepsTheModel() {
    let home = BotFallback(backend: "codex"), work = BotFallback(backend: "codex", loginProfile: "w")
    var draft = BotDraft(name: "Lead")
    draft.backend = "claude"
    draft.fallbacks = [home, work]
    draft.setAgent(work.login)
    #expect(draft.login == work.login && draft.fallbacks == [home])
    draft.model = "gpt"
    draft.setAgent(home.login)
    #expect(draft.model == "gpt" && draft.loginProfile == nil && draft.fallbacks == [])
    draft.threadAgent = BotFallback(backend: "claude")
    draft.threadFallbacks = [home, work]
    draft.setThreadAgent(work.login)
    #expect(draft.threadAgent?.login == work.login && draft.threadFallbacks == [home])
}

@Test func switchingHarnessResetsModelAndEffortTogether() {
    var draft = BotDraft(name: "Reviewer")
    draft.backend = "claude"
    draft.model = "opus"
    draft.modelOptions = ["effort": "high"]
    draft.setAgent(AgentLogin(backend: "claude"))
    #expect(draft.model == "opus" && draft.modelOptions == ["effort": "high"])
    draft.setAgent(AgentLogin(backend: "codex"))
    #expect(draft.model == nil && draft.modelOptions.isEmpty)
    draft.modelOptions = ["reasoning_effort": "low"]
    draft.setAgent(AgentLogin(backend: "claude"))
    #expect(draft.model == nil && draft.modelOptions.isEmpty)
}

@Test func botsMixAgentsWhenTheyRunMoreThanOneCountingFallbacksNotGroups() throws {
    let claude = try bot(#"{"id":"a","backend":"claude"}"#)
    let onCodex = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}}"#)
    let group = try bot(#"{"id":"g","kind":"group","backend":"codex"}"#)
    #expect(onCodex.runningAgent == "codex")
    #expect(try ![claude, bot(#"{"id":"c","backend":"claude"}"#), group].mixesAgents)
    #expect([claude, onCodex].mixesAgents)
}

private let claudeJSON = #"{"id":"claude","name":"Claude Code","available":true,"command":"claude","installHint":"","loginProfiles":[{"id":"a1","signedIn":true},{"id":"a2","signedIn":false},{"id":"a3","signedIn":true}]}"#

@Test func fallbackStepsDecodeAndSendTheirLoginProfile() throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let b = try bot("""
    {"id":"b","backend":"claude","fallbacks":[{"backend":"claude","loginProfile":"a1","model":null},{"backend":"codex","loginProfile":7}],
     "agentStep":{"step":1,"agent":"claude","loginProfile":"a1","since":1},
     "resting":[{"agent":"claude","until":\(soon),"reason":"usageLimit"},{"agent":"claude","loginProfile":"a3","until":\(soon),"reason":"rateLimited"}]}
    """)
    #expect(b.fallbacks?.map(\.loginProfile) == ["a1", nil])
    #expect(b.stepLogin == AgentLogin(backend: "claude", loginProfile: "a1") && b.stepLogin != b.login)
    // A rest belongs to one login, not to the agent.
    #expect(b.rest(of: b.login)?.reason == "usageLimit")
    #expect(b.rest(of: AgentLogin(backend: "claude", loginProfile: "a3"))?.reason == "rateLimited")
    #expect(b.rest(of: AgentLogin(backend: "claude", loginProfile: "a1")) == nil)
    let sent = try #require(updateBody(BotDraft(b))["fallbacks"] as? [[String: Any]])
    // The default login sends null: a step without the key would keep its saved login profile on the host.
    #expect(sent[0]["loginProfile"] as? String == "a1" && sent[1]["loginProfile"] is NSNull)
}

@Test func theBannerTellsTwoLoginsOfOneAgentApart() throws {
    let name: (AgentLogin, Bool) -> String = { login, own in
        login.backend + (login.loginProfile.map { " (\($0))" } ?? (own ? " (Default login profile)" : ""))
    }
    let onProfile = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"claude","loginProfile":"Work","since":1}}"#)
    #expect(onProfile.stepBanner(name) == "Using claude (Work) while claude (Default login profile) can't answer")
    let onCodex = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}}"#)
    #expect(onCodex.stepBanner(name) == "Using codex while claude can't answer")
    #expect(try bot(#"{"id":"b","backend":"claude"}"#).stepBanner(name) == nil)
}

@Test func onlyAUsageLimitGivesTheBannerAResetTime() throws {
    let name: (AgentLogin, Bool) -> String = { login, _ in login.backend }
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let resting = { (reason: String) in
        try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1},"resting":[{"agent":"claude","until":\#(soon),"reason":"\#(reason)"}]}"#)
    }
    let clock = RelativeTime.clock(Date(milliseconds: soon))
    #expect(try resting("usageLimit").stepBanner(name) == "Using codex: claude reached its usage limit, resets \(clock)")
    for reason in ["signedOut", "rateLimited", "outOfCredits", "overloaded", "notStarting"] {
        #expect(try resting(reason).stepBanner(name)?.contains("resets") == false, "\(reason)")
    }
    #expect(try resting("signedOut").stepBanner(name) == "Using codex while claude is signed out")
    // The same words as the message box's status row, the recovered line too.
    let back = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1,"headBack":true}}"#)
    #expect(back.stepBanner(name) == "claude has recovered; your next message goes back to it")
}

@Test func everyBannerTheHostCanCauseIsTranslated() throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    // The reasons `rest::record` rests an agent for, and none; a missing model or mode never rests one.
    for reason in [nil, "usageLimit", "outOfCredits", "rateLimited", "overloaded", "signedOut", "notStarting"] {
        let rest = reason.map { #","resting":[{"agent":"claude","until":\#(soon),"reason":"\#($0)"}]"# } ?? ""
        let b = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}\#(rest)}"#)
        let key = try #require(b.stepBannerPhrase { login, _ in login.backend }).key
        #expect(L10n.tr(key, preference: .zhHant) != key, "\(reason ?? "none")")
        // A rest line goes through the catalog's "{time}" templates: a reworded line or key falls back to English.
        if reason != nil {
            let line = try #require(b.rest(of: b.login)).line
            #expect(L10n.tr(line, preference: .zhHant) != line, "\(reason ?? "")")
        }
    }
    #expect(L10n.fill(L10n.tr("Using {to} while {own} is signed out", preference: .zhHant), ["to": "Codex", "own": "Kimi Code"])
        == "正在使用 Codex，Kimi Code 已登出")
}

@Test func aLoginProfileNameHoldingWhileStaysOneName() throws {
    let name: (AgentLogin, Bool) -> String = { login, own in
        login.backend + (login.loginProfile.map { " (\($0))" } ?? (own ? " (Default login profile)" : ""))
    }
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let signingOut = try bot("""
    {"id":"b","backend":"claude","loginProfile":"Work while traveling","agentStep":{"step":1,"agent":"codex","since":1},
     "resting":[{"agent":"claude","loginProfile":"Work while traveling","until":\(soon),"reason":"signedOut"}]}
    """)
    let phrase = try #require(signingOut.stepBannerPhrase(name: name))
    // The phrase keeps its slot, and the whole name is one value: translating the phrase never sees the name.
    #expect(phrase.key == "Using {to} while {own} is signed out")
    #expect(phrase.values == ["to": "codex", "own": "claude (Work while traveling)"])
    #expect(L10n.fill(phrase.key, phrase.values) == "Using codex while claude (Work while traveling) is signed out")
}

@Test func freeLoginsAreTheDefaultAndSignedInLoginProfilesTheChainLacks() throws {
    let claude = try JSONDecoder().decode(Backend.self, from: Data(claudeJSON.utf8))
    #expect(claude.freeLogins(taken: []) == [nil, "a1", "a3"])
    // The bot on the default login, a step on a1: only a3 is left; another agent's logins don't count.
    let taken = [AgentLogin(backend: "claude"), AgentLogin(backend: "claude", loginProfile: "a1"), AgentLogin(backend: "codex", loginProfile: "a3")]
    #expect(claude.freeLogins(taken: taken) == ["a3"])
    #expect(claude.freeLogins(taken: taken + [AgentLogin(backend: "claude", loginProfile: "a3")]).isEmpty)
    let plain = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"codex","name":"Codex","available":true,"command":"codex","installHint":""}"#.utf8))
    #expect(plain.freeLogins(taken: []) == [nil] && plain.freeLogins(taken: [AgentLogin(backend: "codex")]).isEmpty)
}

@Test func anAgentIsPickedOncePerLogin() throws {
    let claude = try JSONDecoder().decode(Backend.self, from: Data(claudeJSON.utf8))
    let codex = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"codex","name":"Codex","available":true,"command":"codex","installHint":""}"#.utf8))
    // Signed-out a2 only while it's the one picked; a profile without a name is a new one.
    #expect(claude.loginSeats(label: "Claude Code", on: AgentLogin(backend: "codex")).map(\.name)
        == ["Claude Code · Default login profile", "Claude Code · New login profile", "Claude Code · New login profile"])
    // The agent and the login apart, for a title over a subtitle.
    #expect(claude.loginSeats(label: "Claude Code", on: AgentLogin(backend: "codex")).map { [$0.agent, $0.account] }
        == [["Claude Code", "Default login profile"], ["Claude Code", "New login profile"], ["Claude Code", "New login profile"]])
    #expect(claude.loginSeats(label: "Claude Code", on: AgentLogin(backend: "claude", loginProfile: "a2")).map(\.login.loginProfile) == [nil, "a1", "a2", "a3"])
    #expect(claude.loginSeats(label: "Claude Code", on: AgentLogin(backend: "claude"), logins: ["a3"]).map(\.login) == [AgentLogin(backend: "claude", loginProfile: "a3")])
    // Without login profiles, just the agent.
    #expect(codex.loginSeats(label: "Codex", on: AgentLogin(backend: "claude")) == [LoginSeat(login: AgentLogin(backend: "codex"), agent: "Codex")])
}

@Test func aDefaultLoginThatIsNotThereIsLeftOut() throws {
    var claude = try JSONDecoder().decode(Backend.self, from: Data(claudeJSON.utf8))
    func logins(on: AgentLogin) -> [String?] { claude.loginSeats(label: "Claude Code", on: on).map(\.login.loginProfile) }
    claude.signedIn = false
    #expect(logins(on: AgentLogin(backend: "codex")) == ["a1", "a3"], "an older host: signed out is enough")
    #expect(logins(on: AgentLogin(backend: "claude")) == [nil, "a1", "a3"], "the one in use stays")
    #expect(logins(on: AgentLogin(backend: "claude", loginProfile: "a2")) == ["a1", "a2", "a3"])
    claude.defaultLogin = true
    #expect(logins(on: AgentLogin(backend: "codex")) == [nil, "a1", "a3"], "the host decides")
}

@Test func anAgentWithoutALoginIsNotListedUnlessItIsInUse() throws {
    let dirac = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"dirac","name":"Dirac","available":true,"command":"","installHint":"","defaultLogin":false,"loginProfiles":[]}"#.utf8))
    let claude = BotFallback(backend: "claude")
    #expect(dirac.loginSeats(label: "Dirac", on: claude.login).isEmpty)
    #expect(dirac.loginSeats(label: "Dirac", on: AgentLogin(backend: "dirac")).map(\.login) == [AgentLogin(backend: "dirac")])
    #expect(BotFallback.addChoices([dirac], head: claude, taken: [claude]) { _ in nil }.isEmpty)
}

@Test func aStepPickedInPlaceGetsItsOwnBackOnItsOwnAgent() throws {
    let claude = try JSONDecoder().decode(Backend.self, from: Data(claudeJSON.utf8))
    let codex = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"codex","name":"Codex","available":true,"command":"codex","installHint":""}"#.utf8))
    let taken = [AgentLogin(backend: "claude"), AgentLogin(backend: "codex")]
    #expect(BotFallback.on(claude, taken: taken) == BotFallback(backend: "claude", loginProfile: "a1"))
    let own = BotFallback(backend: "claude", loginProfile: "a2", model: "opus", modelOptions: ["effort": "high"])
    #expect(BotFallback.on(claude, taken: taken, own: own) == own, "back on its own agent, its model and login come back")
    // A login the chain has comes again on another model: an agent with every login taken lands on its first.
    #expect(BotFallback.on(codex, taken: taken) == BotFallback(backend: "codex"))
    // Its signed-out login stays a choice, and so do the ones the chain has.
    #expect(claude.logins(for: own.login) == [nil, "a1", "a3", "a2"])
}

@Test func oneLoginComesAgainOnAnotherModel() {
    let opus = BotFallback(backend: "claude", model: "opus"), sonnet = BotFallback(backend: "claude", model: "sonnet")
    #expect(!opus.sameStep(sonnet))
    #expect(BotFallback(backend: "claude").sameStep(BotFallback(backend: "claude", model: "default")), "default is no model")
    // A head now on a login the chain goes from one model to another on keeps its other models; a lone step there goes.
    let chain = [sonnet, BotFallback(backend: "claude"), BotFallback(backend: "codex")]
    #expect(chain.behind(opus) == [sonnet, BotFallback(backend: "claude"), BotFallback(backend: "codex")])
    #expect(chain.behind(sonnet) == [BotFallback(backend: "claude"), BotFallback(backend: "codex")])
    #expect([BotFallback(backend: "codex", model: "o3")].behind(BotFallback(backend: "codex")).isEmpty)
    // Two models of one login name their models; the host says how the head's own model rests.
    let soon = Date.now.addingTimeInterval(3600)
    let run = FallbackRun(on: AgentLogin(backend: "claude"), head: AgentLogin(backend: "claude"),
                          headRest: HeadRest(until: Int64(soon.timeIntervalSince1970 * 1000), reason: "usageLimit"), models: ("sonnet", "opus"))
    let phrase = run.status { login, _ in login.backend }
    #expect(L10n.fill(phrase.key, phrase.values) == "Using claude · sonnet: claude · opus reached its usage limit, resets \(RelativeTime.clock(soon))")
}

@Test func switchingAgentKeepsItsStepsOnOtherLoginProfiles() {
    var draft = BotDraft(name: "Lead")
    draft.fallbacks = [BotFallback(backend: "codex"), BotFallback(backend: "codex", loginProfile: "a1"), BotFallback(backend: "gemini")]
    draft.setAgent(AgentLogin(backend: "codex"))
    #expect(draft.fallbacks?.map(\.login) == [AgentLogin(backend: "codex", loginProfile: "a1"), AgentLogin(backend: "gemini")])
}

@Test func aChatOnAFallbackRunsThatStepAndKnowsWhenItsOwnRecovered() throws {
    let own = try bot(#"{"id":"b","backend":"claude","model":"opus","modelOptions":{"effort":"high"}}"#)
    #expect(own.chatPick == ThreadPick(login: AgentLogin(backend: "claude"), model: ThreadSetup.Model(id: "opus", options: ["effort": "high"])))
    #expect(own.fallbackRun == nil)
    let onStep = try bot("""
    {"id":"b","backend":"claude","model":"opus","fallbacks":[{"backend":"codex","loginProfile":"w","model":"gpt-5.5"}],
     "agentStep":{"step":1,"agent":"codex","loginProfile":"w","model":"gpt-5.5","modelOptions":{"effort":"low"},"since":1,"reason":"usageLimit","headBack":true}}
    """)
    // The message box shows (and picks from) what actually runs.
    #expect(onStep.chatPick == ThreadPick(login: AgentLogin(backend: "codex", loginProfile: "w"),
                                          model: ThreadSetup.Model(id: "gpt-5.5", options: ["effort": "low"])))
    #expect(onStep.runningAgent == "codex")
    #expect(onStep.fallbackRun == FallbackRun(on: AgentLogin(backend: "codex", loginProfile: "w"), head: AgentLogin(backend: "claude"), headBack: true,
                                              models: ("gpt-5.5", "opus")))
    // An older host's step: no settings, never recovered.
    let older = try bot(#"{"id":"b","backend":"claude","agentStep":{"step":1,"agent":"codex","since":1}}"#)
    #expect(older.agentStep?.modelOptions == [:] && older.agentStep?.headBack == false)
}

@Test func theStatusRowSaysWhyAndWhenTheHeadComesBack() {
    let soon = Date.now.addingTimeInterval(3600)
    let ms = Int64(soon.timeIntervalSince1970 * 1000)
    let name = { (login: AgentLogin, _: Bool) in login.backend }
    let english = { (phrase: FallbackPhrase) in L10n.fill(phrase.key, phrase.values) }
    let on = AgentLogin(backend: "codex"), head = AgentLogin(backend: "claude")
    let limit = FallbackRun(on: on, head: head, headRest: HeadRest(until: ms, reason: "usageLimit"))
    #expect(english(limit.status(name: name)) == "Using codex: claude reached its usage limit, resets \(RelativeTime.clock(soon))")
    let signedOut = FallbackRun(on: on, head: head, headRest: HeadRest(until: ms, reason: "signedOut"))
    #expect(english(signedOut.status(name: name)) == "Using codex while claude is signed out")
    // Recovered: the host says so, or the rest it named is over.
    let back = FallbackRun(on: on, head: head, headBack: true)
    #expect(english(back.status(name: name)) == "claude has recovered; your next message goes back to it")
    let over = FallbackRun(on: on, head: head, headRest: HeadRest(until: 1, reason: "usageLimit"))
    #expect(over.status(name: name) == back.status(name: name))
    #expect(english(FallbackRun(on: on, head: head).status(name: name)) == "Using codex while claude can't answer")
}

@Test func theStatusRowSaysInShortWhyTheHeadRests() {
    let soon = Date.now.addingTimeInterval(3600)
    let ms = Int64(soon.timeIntervalSince1970 * 1000)
    let on = AgentLogin(backend: "codex"), head = AgentLogin(backend: "claude")
    let limit = FallbackRun(on: on, head: head, headRest: HeadRest(until: ms, reason: "usageLimit")).shortStatus()
    #expect(limit.model == nil && limit.reason == "Usage limit")
    #expect(limit.detail == FallbackPhrase(key: "Resets {time}", values: ["time": RelativeTime.clock(soon)]))
    let signedOut = FallbackRun(on: on, head: head, headRest: HeadRest(until: ms, reason: "signedOut")).shortStatus()
    #expect(signedOut.reason == "Signed out" && signedOut.detail == nil, "only a usage limit says a time")
    let over = FallbackRun(on: on, head: head, headRest: HeadRest(until: 1, reason: "usageLimit"))
    #expect(over.isBack() && over.shortStatus().reason == "Recovered")
    #expect(FallbackRun(on: on, head: head).shortStatus().reason == "Can't answer")
    // A step on the head's own login says which of its models rests.
    let models = FallbackRun(on: head, head: head, headRest: HeadRest(until: ms, reason: "usageLimit"), models: ("sonnet", "opus"))
    #expect(models.shortStatus().model == "opus")
}

@Test func aModelRestingOnItsOwnLeavesTheLoginRunning() throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let b = try bot("""
    {"id":"b","backend":"claude","resting":[{"agent":"claude","until":\(soon),"reason":"usageLimit","model":"opus"}]}
    """)
    let claude = AgentLogin(backend: "claude")
    #expect(b.rest(of: claude) == nil)
    #expect(b.resting.rest(of: claude, model: "claude-opus-4-5")?.model == "opus")
    #expect(b.resting.rest(of: claude, model: "claude-sonnet-4-5") == nil)
    #expect(b.resting.rest(of: AgentLogin(backend: "claude", loginProfile: "w"), model: "claude-opus-4-5") == nil)
    #expect(b.resting.first?.shortLine.hasPrefix("Resets ") == true)
    #expect(AgentRest(agent: "claude", until: 0, reason: "signedOut").shortLine == "Signed out")
    let refused = AgentRest(agent: "opencode", until: soon, reason: "providerAuth", model: "gateway/glm")
    #expect(refused.shortLine == "Provider refused", "the provider of that model refused its key")
}

@Test func aModelOfAnotherAgentRestsByItsId() throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let b = try bot("""
    {"id":"b","backend":"opencode","resting":[{"agent":"opencode","until":\(soon),"reason":"usageLimit","model":"gateway/glm"}]}
    """)
    let openCode = AgentLogin(backend: "opencode")
    #expect(b.resting.rest(of: openCode, model: "gateway/glm") != nil)
    #expect(b.resting.rest(of: openCode, model: "gateway/glm-5") == nil, "another model whose id starts the same")
    #expect(b.resting.rest(of: openCode, model: nil) == nil)
}

/// No model picked is the agent's default, which is Opus on Claude Code.
@Test(arguments: [nil, "", "default"]) func anAgentWithNoModelPickedRestsWithItsDefault(none: String?) throws {
    let soon = Int64(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let b = try bot("""
    {"id":"b","backend":"claude","resting":[{"agent":"claude","until":\(soon),"reason":"usageLimit","model":"opus"},
    {"agent":"claude","loginProfile":"w","until":\(soon),"reason":"usageLimit","model":"fable"},
    {"agent":"kimi","until":\(soon),"reason":"usageLimit","model":"default"}]}
    """)
    #expect(b.resting.rest(of: AgentLogin(backend: "claude"), model: none) != nil)
    #expect(b.resting.rest(of: AgentLogin(backend: "claude", loginProfile: "w"), model: none) == nil, "another family rests")
    #expect(b.resting.rest(of: AgentLogin(backend: "kimi"), model: none) != nil)
}

@Test func resendAndModelFallbackNoticesDecodeLeniently() throws {
    func entry(_ data: String) throws -> Entry {
        try JSONDecoder().decode(Entry.self, from: Data(#"{"id":"e","seq":1,"botId":"b","rev":1,"kind":"notice","turn":1,"createdAt":0,"updatedAt":0,"data":\#(data)}"#.utf8))
    }
    let at = Date.now.addingTimeInterval(3600)
    let ms = Int64(at.timeIntervalSince1970 * 1000)
    let pending = try entry(#"{"text":"x","resend":{"at":\#(ms),"state":"pending"}}"#)
    #expect(pending.data.resend == Resend(at: ms, state: .pending))
    #expect(pending.data.resend?.line { $0 } == "Will resend at \(RelativeTime.clock(at))")
    #expect(try entry(#"{"resend":{"at":\#(ms),"state":"cancelled"}}"#).data.resend?.line { $0 } == "Resend cancelled")
    // A state a newer host adds still reads, without Cancel; one with no time shows as a plain notice.
    #expect(try entry(#"{"resend":{"at":\#(ms),"state":"later"}}"#).data.resend?.state == nil)
    #expect(try entry(#"{"resend":{"state":"pending"}}"#).data.resend?.line() == nil)
    #expect(try entry(#"{"resend":7}"#).data.resend?.at == nil)
    let model = try entry(#"{"modelFallback":{"agent":"claude","from":"Fable","to":"Opus","resetsAt":1}}"#)
    #expect(model.data.modelFallback?.line { $0 } == "Fable reached its weekly limit; Opus carries on")
    #expect(try entry(#"{"modelFallback":{"from":"Fable"}}"#).data.modelFallback?.line() == nil)
}

@Test func theOwnAgentsOtherSignedInLoginsAreSuggestedFirst() throws {
    let agent = try JSONDecoder().decode(Backend.self, from: Data("""
    {"id":"claude","name":"Claude Code","available":true,"command":"claude","installHint":"","signedIn":true,
     "loginProfiles":[{"id":"w","name":"Work","signedIn":true},{"id":"x","name":"Old","signedIn":false}]}
    """.utf8))
    #expect(agent.suggestedLogins(taken: [AgentLogin(backend: "claude")]) == ["w"])
    #expect(agent.suggestedLogins(taken: [AgentLogin(backend: "claude", loginProfile: "w")]) == [nil])
    var signedOut = agent
    signedOut.signedIn = false
    #expect(signedOut.suggestedLogins(taken: [AgentLogin(backend: "claude", loginProfile: "w")]).isEmpty)
}

@Test func threadPermissionsDecodeAsTheHostSendsThemAndAsNothingFromAnOlderHost() throws {
    let task = { (json: String) in try JSONDecoder().decode(WorkTask.self, from: Data(json.utf8)) }
    let full = try task(#"{"id": "a", "status": "working", "permissions": {"mode": "agent-full-access"}}"#)
    #expect(full.permissions == WorkTask.Permissions(mode: "agent-full-access"))
    let own = try task(#"{"id": "b", "status": "working", "permissions": {"mode": null, "own": true}}"#)
    #expect(own.permissions == WorkTask.Permissions(mode: nil, own: true))
    #expect(try task(#"{"id": "c", "status": "working"}"#).permissions == nil)
    // Kept as it came, through the app's own copy.
    let copy = try JSONDecoder().decode(WorkTask.self, from: JSONEncoder().encode(own))
    #expect(copy.permissions == own.permissions)
}

@Test func aThreadsFastModeAndCompactionDecodeAndItsFooterSendsOnlyWhatChanged() throws {
    let task = { (json: String) in try JSONDecoder().decode(WorkTask.self, from: Data(json.utf8)) }
    let row = try task(#"{"id": "a", "status": "working", "permissions": {"mode": "plan", "own": true}, "fastMode": true, "compaction": 120000}"#)
    #expect(row.fastMode && row.compaction == .tokens(120_000))
    let old = try task(#"{"id": "b", "status": "working"}"#)
    #expect(!old.fastMode && old.compaction == nil)
    let copy = try JSONDecoder().decode(WorkTask.self, from: JSONEncoder().encode(row))
    #expect(copy.fastMode == row.fastMode && copy.compaction == row.compaction)
    let saved = ThreadOptions(row)
    #expect(saved == ThreadOptions(mode: "plan", fastMode: true, compaction: .tokens(120_000)))
    #expect(saved.changes(from: saved) == nil)
    var edited = saved
    edited.compaction = .early
    let changes = try #require(edited.changes(from: saved))
    let body = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(changes)) as? [String: Any])
    #expect(body.keys.sorted() == ["compaction"] && body["compaction"] as? String == "early")
    let follow = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(ThreadOptions.followBot)) as? [String: Any])
    #expect(follow.keys.sorted() == ["follow"])
}

@Test func aThreadsModeThatWaitsIsWhatItsFooterChangesFrom() throws {
    let task = { (json: String) in try JSONDecoder().decode(WorkTask.self, from: Data(json.utf8)) }
    let row = try task(#"{"id": "a", "status": "working", "permissions": {"mode": "default", "waits": {"name": "Manual", "next": "auto"}}}"#)
    #expect(row.permissions == WorkTask.Permissions(mode: "default", waits: ModeWaits(name: "Manual", next: "auto")))
    let saved = ThreadOptions(row)
    #expect(saved.mode == "auto")
    var back = saved
    back.mode = row.permissions?.mode
    #expect(back.changes(from: saved)?.mode == "default", "picking the running mode back is sent: nothing waits any more")
    let unset = try task(#"{"id": "a", "status": "working", "permissions": {"mode": "auto", "waits": {"name": "Auto", "next": null}}}"#)
    #expect(unset.permissions?.picked == nil, "the agent's default waits")
}

@Test func threadSettingsCarryTheirOwnOptionsCopiedFromTheChatAndShowTheChatsUntilSet() throws {
    let saved = try bot(#"""
    {"id":"b","backend":"claude","mode":"plan","fastMode":true,"compaction":"early","threadAgent":null,"threadFallbacks":[]}
    """#)
    let draft = BotDraft(saved)
    #expect(draft.threadMode == nil && draft.threadFastMode == nil && draft.threadCompaction == nil)
    var on = draft
    on.setThreadSettings(true, backends: [])
    #expect(on.threadMode == "plan" && on.threadFastMode == true && on.threadCompaction == .early)
    let body = try updateBody(on)
    #expect(body["threadMode"] as? String == "plan" && body["threadFastMode"] as? Bool == true && body["threadCompaction"] as? String == "early")
    var older = draft
    older.setThreadSettings(true, backends: [], options: false)
    #expect(older.threadMode == nil && older.threadFastMode == nil && older.threadCompaction == nil)
    #expect(try updateBody(older)["threadMode"] == nil, "an older host gets none")
    var off = on
    off.setThreadSettings(false, backends: [])
    #expect(off.threadMode == nil && off.threadFastMode == nil && off.threadCompaction == nil)
    // Unset, the card shows the chat's: Fast mode only on the chat's agent.
    var followsChat = older
    #expect(followsChat.threadsMode == "plan" && followsChat.threadsFastMode && followsChat.threadsCompaction == .early)
    followsChat.setThreadAgent(AgentLogin(backend: "codex"))
    #expect(!followsChat.threadsFastMode)
    // Another agent's threads start without Fast mode.
    var custom = draft
    custom.backend = "custom"
    let gemini = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"gemini","name":"Gemini","available":true,"command":"gemini","installHint":""}"#.utf8))
    custom.setThreadSettings(true, backends: [gemini])
    #expect(custom.threadFastMode == false && custom.threadMode == "plan")
    let set = try bot(#"{"id":"b","backend":"claude","threadAgent":{"backend":"codex"},"threadFallbacks":[],"threadMode":"auto","threadFastMode":false,"threadCompaction":90000}"#)
    #expect(set.threadMode == "auto" && set.threadFastMode == false && set.threadCompaction == .tokens(90_000))
}

@Test func plusOffersALoginTheChainHasAgainOnAModelItDoesntRunUntilTheyRunOut() throws {
    let claude = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"claude","name":"Claude Code","available":true,"command":"claude","installHint":""}"#.utf8))
    let codex = try JSONDecoder().decode(Backend.self, from: Data(#"{"id":"codex","name":"Codex","available":true,"command":"codex","installHint":""}"#.utf8))
    func listed(_ ids: [String]) throws -> AgentModels {
        let models = ([#"{"id":"default","name":"Default (recommended)"}"#] + ids.map { #"{"id":"\#($0)","name":"\#($0.uppercased())"}"# }).joined(separator: ",")
        return try JSONDecoder().decode(AgentModels.self, from: Data(#"{"models":[\#(models)]}"#.utf8))
    }
    let codexModels = try listed(["o3", "o4"])
    let head = BotFallback(backend: "claude", model: "opus")
    let onCodex = [head, BotFallback(backend: "codex")]
    func steps(_ chain: [BotFallback], _ models: (AgentLogin) -> AgentModels?, head: BotFallback = head) -> [String] {
        BotFallback.addChoices([claude, codex], head: head, taken: chain, models: models)
            .map { "\($0.step.backend):\($0.step.model ?? "-")\($0.unknown ? "?" : "")" }
    }
    let withCodex = { (login: AgentLogin) in login.backend == "codex" ? codexModels : nil }
    #expect(steps(onCodex, withCodex) == ["claude:-", "codex:o3"])
    // Added twice, the same login goes on to its next model; once it runs every one it isn't offered.
    #expect(steps(onCodex + [BotFallback(backend: "codex", model: "o3")], withCodex) == ["claude:-", "codex:o4"])
    #expect(steps(onCodex + [BotFallback(backend: "codex", model: "o3"), BotFallback(backend: "codex", model: "o4")], withCodex) == ["claude:-"])
    // Its list not loaded yet: offered but not to be picked (it would repeat a step), never taken for used up.
    #expect(steps(onCodex) { _ in nil } == ["claude:-", "codex:-?"])
    // The head on the agent's default: its own login comes again on the first listed model it doesn't run.
    let onDefault = BotFallback(backend: "claude")
    let claudeModels = try listed(["sonnet", "opus"])
    #expect(steps([onDefault], { $0.backend == "claude" ? claudeModels : nil }, head: onDefault) == ["claude:sonnet", "codex:-"])
    // A row moved to a login keeps its model there unless another step runs it.
    let keep = BotFallback(backend: "codex", loginProfile: "p", model: "o3", modelOptions: ["effort": "high"])
    #expect(BotFallback.landing(on: AgentLogin(backend: "codex"), taken: onCodex, models: codexModels, keep: keep)
        == .step(BotFallback(backend: "codex", model: "o3", modelOptions: ["effort": "high"])))
    #expect(BotFallback.landing(on: AgentLogin(backend: "codex"), taken: onCodex + [BotFallback(backend: "codex", model: "o3"), BotFallback(backend: "codex", model: "o4")], models: codexModels) == .used)
}
