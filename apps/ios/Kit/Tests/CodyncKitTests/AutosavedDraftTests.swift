import Foundation
import Testing
@testable import CodyncKit

private func bot(_ fields: String = "", backend: String = "claude") throws -> Bot {
    try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b","name":"Ada","backend":"\#(backend)","cwd":"/tmp"\#(fields)}"#.utf8))
}

@MainActor struct AutosavedDraftTests {
    @Test func aSettingChangedBackWhileItsSaveIsOutStaysAndIsSentOnceThatSaveLands() throws {
        let (off, on) = (try bot(), try bot(#","notify":true"#))
        let form = AutosavedDraft(off)
        form.draft.notify = true
        #expect(form.send(over: off)?.notify == true)
        form.draft.notify = nil
        form.follow(on)
        #expect(form.draft.notify == nil, "the echo, before the answer")
        form.landed(on)
        #expect(form.draft.notify == nil, "the answer")
        #expect(form.send(over: on) == BotDraft(off))
        form.landed(off)
        #expect(form.send(over: off) == nil, "nothing left to save")
    }

    @Test func aLimitChangedBackWhileItsSaveIsOutStays() throws {
        func limits(_ rounds: Int, _ tasks: Int) throws -> Bot {
            try bot(#","limits":{"groupRounds":{"on":true,"at":\#(rounds)},"waitingTasks":{"on":true,"at":\#(tasks)}}"#)
        }
        let form = AutosavedDraft(try limits(5, 5))
        form.draft.limits?["groupRounds"] = try limits(9, 5).limits?["groupRounds"]
        _ = form.send(over: try limits(5, 5))
        form.draft.limits?["groupRounds"] = try limits(5, 5).limits?["groupRounds"]
        form.landed(try limits(9, 9))
        #expect(form.draft.limits == (try limits(5, 9).limits), "the undo stays, a limit changed elsewhere shows")
    }

    @Test func aChangeMadeElsewhereWhileASaveIsOutShowsAndIsNotSavedOver() throws {
        let form = AutosavedDraft(try bot())
        form.draft.notify = true
        _ = form.send(over: try bot())
        form.follow(try bot(#","model":"opus""#))
        let both = try bot(#","model":"opus","notify":true"#)
        form.landed(both)
        #expect(form.draft == BotDraft(both))
        #expect(form.send(over: both) == nil)
        form.follow(try bot(#","model":"opus","notify":false"#))
        #expect(form.draft.notify == false, "a field whose save landed follows the host again")
    }

    @Test func aRefusedSaveLeavesTheEditInTheFormAndUndoingItSendsNothing() throws {
        let saved = try bot()
        let form = AutosavedDraft(saved)
        form.draft.notify = true
        _ = form.send(over: saved)
        form.landed(nil)
        #expect(form.draft.notify == true)
        form.draft.notify = nil
        #expect(form.send(over: saved) == nil)
    }

    @Test func anUneditedDraftIsNeverWrittenBackOverAnAgentChangedMeanwhile() throws {
        let form = AutosavedDraft(try bot(backend: "custom"))
        #expect(form.send(over: try bot(backend: "kimi")) == nil, "the form opened before the agent changed and nothing was typed in it")
    }

    @Test func aDraftsEditsSurviveAnAgentChangedMeanwhile() throws {
        let form = AutosavedDraft(try bot(backend: "custom"))
        form.draft.name = "Grace"
        let sent = try #require(form.send(over: try bot(backend: "kimi")))
        #expect(sent.name == "Grace")
        #expect(sent.backend == "kimi", "the agent the host has now, not the one the form loaded")
    }

    @Test func aDraftTheHostAlreadyHasSendsNothing() throws {
        let form = AutosavedDraft(try bot())
        form.draft.notify = true
        #expect(form.send(over: try bot(#","notify":true"#)) == nil)
    }
}
