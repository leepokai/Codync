import Foundation
import Testing
@testable import CodyncKit

// The computer's installs as the app reads them; Android's `AgentSetupsTest.kt` and the desktop's
// `shared/agent-setups.test.ts` check the same.

private func run(_ term: String, _ state: AgentSetup.State, backend: String = "dsh", step: SetupStep = .install) -> AgentSetup {
    AgentSetup(backend: backend, step: step, term: term, command: "npm install -g x", state: state, code: state == .failed ? 1 : state == .done ? 0 : nil)
}

private func list(_ json: String, event: Bool) -> [AgentSetup]? {
    AgentSetup.list(in: Data(json.utf8), event: event, decoder: JSONDecoder())
}

struct AgentSetupTests {
    @Test func setupsFromTheHostAreReadAndWhatThisAppCantReadIsLeftOut() throws {
        let setups = try #require(list("""
        {"agentSetups": [
            {"backend": "dsh", "step": "install", "term": "a", "command": "npm install -g @deepseek-ai/dsh", "state": "running", "code": null, "elapsed": 3},
            {"backend": "x", "step": "login", "term": "b", "state": "running"},
            {"backend": "x", "step": "install", "term": "c", "state": "later"},
            {"backend": "", "step": "node", "term": "d", "state": "failed", "code": 2},
            {"step": "install", "term": "e", "state": "done"},
            null, 3, "text"]}
        """, event: false))
        #expect(setups.map(\.term) == ["a", "d"])
        #expect(setups[0].command == "npm install -g @deepseek-ai/dsh" && setups[0].code == nil)
        #expect(setups[1].code == 2)
        #expect(list(#"{"agentSetups": [{"backend": "dsh", "step": "install", "term": "f", "state": "done"}]}"#, event: false)?.first?.command == "")
    }

    @Test func aHelloWithoutInstallsIsAnOlderHostAndTheirEventNeverFails() {
        #expect(list(#"{"type": "hello", "rev": 4}"#, event: false) == nil)
        #expect(list(#"{"agentSetups": []}"#, event: false) == [])
        let event = list(#"{"type": "agentSetups", "setups": [{"backend": "dsh", "step": "install", "term": "a", "state": "done", "code": 0}, {"backend": "dsh", "step": "upgrade", "term": "z", "state": "running"}]}"#, event: true)
        #expect(event == [AgentSetup(backend: "dsh", step: .install, term: "a", state: .done, code: 0)])
        #expect(list(#"{"type": "agentSetups", "setups": "garbled"}"#, event: true) == [])
    }

    @Test func theLatestRunOfAStepIsTheOneShownAndNodeBelongsToTheComputer() {
        let setups = [run("old", .failed), run("new", .running), run("node", .running, backend: "", step: .node)]
        #expect(setups.latest(.install, for: "dsh")?.term == "new")
        #expect(setups.latest(.node, for: "claude")?.term == "node")
        #expect(setups.latest(.install, for: "claude") == nil)
        #expect(run("x", .needsInput).isLive && !run("x", .done).isLive)
    }

    @Test func aRowSaysHowARunStandsAndTheSheetOpensOnNoFinishedRun() {
        #expect(run("a", .running).statusPhrase == "Installing…")
        #expect(run("a", .needsInput).statusPhrase == "Needs your input")
        #expect(run("a", .failed).statusPhrase == "Couldn't install")
        #expect(run("a", .done).statusPhrase == nil)
        #expect(run("a", .running).opensSheet && run("a", .needsInput).opensSheet && run("a", .failed).opensSheet)
        // A finished run makes way for a new one.
        #expect(!run("a", .done).opensSheet)
    }

    @Test func aNoticeComesOnceARunEndsOrAsksSomething() {
        let before = [run("a", .running), run("b", .running, backend: "other")]
        let after = [run("a", .done), run("b", .needsInput, backend: "other")]
        #expect(after.noticed(since: before).map(\.term) == ["a", "b"])
        #expect(after.noticed(since: after).isEmpty)
        #expect([run("c", .running)].noticed(since: []).isEmpty)
    }

    @Test func theSheetSaysPreparingInstallingNeedsInputInstalledOrCouldntInstall() {
        #expect(InstallPhase(error: nil, exitCode: nil, state: nil, printed: false) == .preparing)
        #expect(InstallPhase(error: nil, exitCode: nil, state: .running, printed: true) == .installing)
        #expect(InstallPhase(error: nil, exitCode: nil, state: .needsInput, printed: true) == .needsInput)
        #expect(InstallPhase(error: nil, exitCode: 0, state: nil, printed: false) == .done)
        // The terminal knows it ended before the computer says so.
        #expect(InstallPhase(error: nil, exitCode: 1, state: .running, printed: true) == .failed)
        #expect(InstallPhase(error: "that terminal is gone", exitCode: nil, state: nil, printed: false) == .failed)
        #expect(InstallPhase(error: nil, exitCode: nil, state: .done, printed: false) == .done)
        #expect(InstallPhase.failed.texts(code: 3).detail == "It stopped with error {code}. The log is in Details.")
        #expect(InstallPhase.failed.texts(code: nil).detail == "It stopped. The log is in Details.")
        #expect(InstallPhase.needsInput.isLive && !InstallPhase.failed.isLive)
    }

    @Test func aBackendAnOlderHostListsIsEnabledAndNotUninstallable() throws {
        let decoder = JSONDecoder()
        func backend(_ extra: String) throws -> Backend {
            try decoder.decode(Backend.self, from: Data(#"{"id": "claude", "name": "Claude Code", "available": true, "command": "", "installHint": "hint""#.appending(extra) + "}".utf8))
        }
        let older = try backend("")
        #expect(older.isEnabled && !older.canUninstall, "absent fields read as offered, not uninstallable")
        let off = try backend(#", "enabled": false, "uninstallable": true"#)
        #expect(!off.isEnabled && off.canUninstall)
        let on = try backend(#", "enabled": true"#)
        #expect(on.isEnabled && !on.canUninstall)
    }

    @Test func terminalOutputReadsAsTextItsLastLinePastTheCommand() {
        let raw = "\u{1b}[1m$ npm install -g x\u{1b}[0m\r\n\u{1b}]0;npm\u{07}added 3 packages\r\n⠋\r⠙\r\n"
        #expect(TermText.plain(raw) == "$ npm install -g x\nadded 3 packages\n⠙")
        #expect(TermText.lastLine(raw) == "added 3 packages")
        #expect(TermText.lastLine("\u{1b}[2K$ npm install -g x\r\n") == "")
    }
}
