import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

@MainActor @Test func anAgentsRowNamesItsModelAndEffortAndSaysHowItRests() throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in FakeRemote(.ready(.relay)) }
    defer { store.retire() }
    let list = #"{"models":[{"id":"claude-opus-5","name":"Opus","options":[{"id":"effort","name":"Effort","kind":"reasoning","default":"low","values":[{"id":"low","name":"Low"},{"id":"high","name":"High"}]}]}]}"#
    store.keepModels(try JSONDecoder().decode(AgentModels.self, from: Data(list.utf8)), for: AgentLogin(backend: "claude"))
    let later = Int(Date.now.addingTimeInterval(3600).timeIntervalSince1970 * 1000)
    let bot = try JSONDecoder().decode(Bot.self, from: Data(#"""
    {"id":"b","backend":"claude","resting":[{"agent":"claude","until":\#(later),"reason":"usageLimit","model":"opus"},{"agent":"codex","until":\#(later),"reason":"signedOut"}]}
    """#.utf8))

    // Only its model rests: its login answers, so the logo isn't dimmed.
    let opus = store.shown(BotFallback(backend: "claude", model: "claude-opus-5", modelOptions: ["effort": "high"]), bot: bot, fast: true)
    #expect(opus.running == "Opus · High")
    #expect(opus.summary.hasSuffix(" · Opus · High · Fast"))
    #expect(opus.rest?.hasPrefix("Resets ") == true && !opus.resting)
    let codex = store.shown(BotFallback(backend: "codex"), bot: bot)
    #expect((codex.running, codex.rest, codex.resting) == ("Default", "Signed out", true))
    let custom = store.shown(BotFallback(backend: "custom"), bot: nil, command: "my-agent --acp")
    #expect(custom.summary == "Custom command · my-agent --acp")
}
