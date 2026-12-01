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
