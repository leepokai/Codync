import Foundation
import Testing
@testable import CodyncKit

private func bot(backend: String, extra: String = "") throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Ada","backend":"\#(backend)","cwd":"/tmp"\#(extra)}"#.utf8))
}

@Test func anUneditedDraftIsNeverWrittenBackOverAnAgentChangedMeanwhile() throws {
    let loaded = BotDraft(try bot(backend: "custom"))
    let saved = BotDraft(try bot(backend: "kimi"))
    #expect(loaded.edits(from: loaded, onto: saved) == nil, "the form opened before the agent changed and nothing was typed in it")
}

@Test func aDraftsEditsSurviveAnAgentChangedMeanwhile() throws {
    let loaded = BotDraft(try bot(backend: "custom"))
    var edited = loaded
    edited.name = "Grace"
    let saved = BotDraft(try bot(backend: "kimi"))
    let sent = try #require(edited.edits(from: loaded, onto: saved))
    #expect(sent.name == "Grace")
    #expect(sent.backend == "kimi", "the agent the host has now, not the one the form loaded")
}

@Test func aDraftTheHostAlreadyHasSendsNothing() throws {
    let loaded = BotDraft(try bot(backend: "custom"))
    var edited = loaded
    edited.name = "Grace"
    var saved = loaded
    saved.name = "Grace"
    #expect(edited.edits(from: loaded, onto: saved) == nil)
}
