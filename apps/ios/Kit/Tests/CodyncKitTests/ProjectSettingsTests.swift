import Foundation
import Testing
@testable import CodyncKit

private func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }
private func data(_ json: String) throws -> EntryData { try JSONDecoder().decode(EntryData.self, from: Data(json.utf8)) }

/// Answers every call with `reply` and keeps each method's last body.
private actor Recorder: HostTransport {
    let reply: String
    private(set) var bodies: [String: Data] = [:]

    init(reply: String) { self.reply = reply }

    func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data {
        bodies[method] = body
        return Data(reply.utf8)
    }

    nonisolated func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> { AsyncThrowingStream { $0.finish() } }
    nonisolated func states() -> AsyncStream<LinkState> { AsyncStream { $0.finish() } }
}

@Test func projectSettingsDecodeWithTheirFiles() throws {
    let b = try bot("""
    {"id":"b","projectSettings":{"project":"/code/app","state":"on","files":[
      {"path":"CLAUDE.md","agent":"claude","status":"layered","at":".claude/CLAUDE.md"},
      {"path":"AGENTS.md","agent":"codex","status":"kept"},
      {"path":".codex/config.toml","agent":"codex","status":"untrusted"},
      {"path":"GEMINI.md","agent":"gemini","status":"failed"},
      {"path":".mcp.json","agent":"claude","status":"linked","servers":[{"name":"db","as":"db"},{"name":"memory","as":"project-memory"}],"error":"bad json"}
    ]}}
    """)
    let s = try #require(b.projectSettings)
    #expect(s.project == "/code/app" && s.state == .on && s.isOn)
    #expect(s.files.map(\.status) == [.layered, .kept, .untrusted, .failed, .linked])
    #expect(s.files[0].at == ".claude/CLAUDE.md" && s.files[1].at == nil)
    let servers = try #require(s.files[4].servers)
    #expect(servers.map(\.renamed) == [false, true] && servers[1].runsAs == "project-memory")
    #expect(s.files[4].error == "bad json")
}

@Test func projectSettingsAreOptionalAndTolerateUnknownValues() throws {
    // An older host, or a bot without a default project.
    #expect(try bot(#"{"id":"b"}"#).projectSettings == nil)
    #expect(try bot(#"{"id":"b","projectSettings":null}"#).projectSettings == nil)
    // A newer host's state and status.
    let s = try #require(try bot("""
    {"id":"b","projectSettings":{"project":"/p","state":"later","files":[{"path":"x","agent":"claude","status":"mirrored"}]}}
    """).projectSettings)
    #expect(s.state == .unknown && s.files.first?.status == .unknown)
    // A malformed field leaves the rest of the bot.
    let odd = try bot(#"{"id":"b","name":"Ada","projectSettings":{"state":"on"}}"#)
    #expect(odd.projectSettings == nil && odd.name == "Ada")
}

@Test func projectSettingsOfferShowsWhileTheBotIsAsked() throws {
    let asked = try bot(#"{"id":"b","projectSettings":{"project":"/code/app","state":"ask","files":[]}}"#)
    let offer = try data(#"{"text":"Use the project's settings?","style":"info","projectSettings":"/code/app"}"#)
    #expect(offer.projectSettingsPrompt(bot: asked) == .offer)
    // Another project, or the bot already answered elsewhere (settings), or no bot: just the text.
    #expect(try data(#"{"projectSettings":"/code/old"}"#).projectSettingsPrompt(bot: asked) == nil)
    let on = try bot(#"{"id":"b","projectSettings":{"project":"/code/app","state":"on","files":[]}}"#)
    #expect(offer.projectSettingsPrompt(bot: on) == nil)
    #expect(offer.projectSettingsPrompt(bot: nil) == nil)
    // Answered: the answer, whatever the bot says now.
    #expect(try data(#"{"projectSettings":"/code/app","projectSettingsAnswer":"on"}"#).projectSettingsPrompt(bot: asked) == .answered(on: true))
    #expect(try data(#"{"projectSettings":"/code/app","projectSettingsAnswer":"off"}"#).projectSettingsPrompt(bot: on) == .answered(on: false))
    #expect(try data(#"{"projectSettings":"/code/app","projectSettingsAnswer":"maybe"}"#).projectSettingsPrompt(bot: asked) == nil)
    // Not an offer at all.
    #expect(try data(#"{"text":"x"}"#).projectSettingsPrompt(bot: asked) == nil)
}

@Test func setProjectSettingsSendsTheAnswer() async throws {
    let recorder = Recorder(reply: #"{"bot":{"id":"b","projectSettings":{"project":"/p","state":"on","files":[]}}}"#)
    let b = try await HostClient(transport: recorder).setProjectSettings("b", on: true, via: "offer")
    #expect(b.projectSettings?.state == .on)
    let sent = try #require(await recorder.bodies["setProjectSettings"])
    let body = try #require(try JSONSerialization.jsonObject(with: sent) as? [String: Any])
    #expect(body["botId"] as? String == "b" && body["on"] as? Bool == true && body["via"] as? String == "offer")
}

@Test func projectSettingsFilesDecodeTheirNameAndCategory() throws {
    let s = try #require(try bot("""
    {"id":"b","projectSettings":{"project":"/p","state":"on","files":[
      {"path":".claude/skills/animate","name":"animate","category":"skills","agent":"claude","status":"linked"},
      {"path":"x","agent":"claude","status":"linked","category":"hooks"},
      {"path":"AGENTS.md","agent":"codex","status":"linked"}
    ]}}
    """).projectSettings)
    #expect(s.files.map(\.name) == ["animate", "x", "AGENTS.md"])
    #expect(s.files.map(\.category) == [.skills, .unknown, .unknown])
}

private func file(_ path: String, _ category: ProjectSettingsFile.Category, _ status: ProjectSettingsFile.Status = .linked,
                  agent: String = "claude", error: String? = nil) -> ProjectSettingsFile {
    ProjectSettingsFile(path: path, agent: agent, status: status, name: path.split(separator: "/").last.map(String.init),
                        category: category, error: error)
}

@Test func projectSettingsGroupByAgentThenCategoryInOrder() {
    let s = ProjectSettings(project: "/p", state: .on, files: [
        file(".claude/skills/animate", .skills),
        file("AGENTS.md", .instructions, agent: "codex"),
        file("CLAUDE.md", .instructions),
        file("odd", .unknown),
        file(".mcp.json", .mcp),
        file(".claude/skills/review", .skills),
        file(".claude/agents/critic.md", .agents),
        file(".codex/config.toml", .settings, agent: "codex"),
    ])
    let groups = s.groups()
    #expect(groups.map(\.id) == ["claude:instructions", "claude:mcp", "claude:skills", "claude:agents", "claude:unknown",
                                 "codex:instructions", "codex:settings"])
    #expect(groups[2].files.map(\.name) == ["animate", "review"])
    #expect(ProjectSettingsGroup.byAgent(groups).map(\.agent) == ["claude", "codex"])
    #expect(ProjectSettingsGroup.byAgent(groups).map(\.groups.count) == [5, 2])
    #expect(s.isSearchable)
    #expect(!ProjectSettings(project: "/p", state: .on, files: Array(s.files.prefix(6))).isSearchable)
    #expect(s.activeFilter(" anim ") == "anim")
    #expect(ProjectSettings(project: "/p", state: .on, files: Array(s.files.prefix(6))).activeFilter("anim").isEmpty)
}

@Test func projectSettingsGroupSummaryPutsProblemsLast() {
    let s = ProjectSettings(project: "/p", state: .on, files: [
        file("a", .skills, .failed), file("b", .skills, .kept), file("c", .skills, .linked),
        file("d", .skills, .unknown), file("e", .skills, .layered), file("f", .skills, .linked), file("g", .skills, .untrusted),
        file("CLAUDE.md", .instructions), file(".mcp.json", .mcp, error: "bad json"),
    ])
    let groups = s.groups()
    let skills = groups[2]
    #expect(skills.summary.map(\.key) == ["{count} linked", "{count} under the bot's own", "{count} not used",
                                          "{count} not trusted", "{count} couldn't link"])
    #expect(skills.summary.map(\.count) == [2, 1, 1, 1, 1])
    #expect(groups.map(\.hasProblem) == [false, true, true])
    #expect(groups[0].summary.map(\.key) == ["{count} linked"])
    // A folded agent sums up all its files, the same way.
    #expect(s.files.statusSummary.map(\.count) == [4, 1, 1, 1, 1])
}

@Test func projectSettingsFilterMatchesNameOrPathAnyCase() {
    let s = ProjectSettings(project: "/p", state: .on, files: [
        file("CLAUDE.md", .instructions), file(".claude/skills/animate", .skills), file(".claude/skills/review", .skills),
        file(".claude/commands/ship.md", .commands),
    ])
    #expect(s.groups(filter: "ANIM").map { $0.files.map(\.name) } == [["animate"]])
    #expect(s.groups(filter: "skills/").map(\.id) == ["claude:skills"])
    #expect(s.groups(filter: "claude").count == 3)
    #expect(s.groups(filter: "nothing").isEmpty)
    #expect(s.groups(filter: "  ").count == 3)
}
