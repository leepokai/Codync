import Foundation
import Testing
@testable import CodyncKit

private let vps = #"{"computer":"vps","computerId":"c-vps","network":"n1","online":true,"reach":"ready","allowed":{"files":true,"shell":false,"screen":false,"folders":["/srv/app"]},"pending":null,"computerUse":false,"os":"linux","version":"2.65.0","answeredAt":1766140320000,"jobs":[{"job":"j1","command":"npm run dev","cwd":"/srv/app","started":1766140000000,"running":true,"sandboxed":false},{"job":"j2","command":"make","cwd":"/srv/app","running":false,"exitCode":0}]}"#
private let studio = #"{"computer":"studio-mac","computerId":"c-studio","network":"n1","online":false,"reach":"away","allowed":null,"pending":{"files":true,"shell":true,"screen":false,"folders":["/Users/me/site"]},"computerUse":true,"os":"macos","version":"2.65.0","answeredAt":1766140320000}"#
private let desk = #"{"computer":"desk","computerId":"c-desk","network":"n1","online":true,"reach":"tooOld","allowed":null}"#

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private func keys(_ change: BotComputerChange) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(change)) as? [String: Any])
}

@Test func theBotsOtherComputersReadWithWhatEachAllowsAndRuns() throws {
    let list = try decode(BotComputers.self, #"{"inNetwork":true,"computers":[\#(vps),\#(studio),\#(desk),{"online":true}]}"#)
    #expect(list.inNetwork)
    #expect(list.computers.map(\.computer) == ["vps", "studio-mac", "desk"], "a row without a name is left out")

    let first = list.computers[0]
    #expect(first.isOn && !first.waitsForAllow && first.editable)
    #expect(first.shown == RemoteGrant(files: true, folders: ["/srv/app"]))
    #expect(first.jobs.map(\.id) == ["j1", "j2"] && first.running.map(\.command) == ["npm run dev"])
    #expect(!first.canRaise(.screen) && first.canRaise(.shell), "Use the computer only where its screen can be used")
    #expect(list.withFiles.map(\.computer) == ["vps"], "only a computer that lets the bot work in its files holds a thread's folder")

    let away = list.computers[1]
    #expect(away.isOn && away.waitsForAllow && !away.editable, "an away row is read only")
    #expect(away.shown?.shell == true, "the toggles show what waits for Allow")
    #expect(away.status == .away(since: Date(timeIntervalSince1970: 1_766_140_320)))
    #expect(away.jobs.isEmpty, "no jobs from a computer that wasn't asked")

    let old = list.computers[2]
    #expect(old.status == .tooOld && !old.editable && !old.isOn)
}

@Test func aRowFromANewerHostStillReads() throws {
    let row = try decode(BotComputer.self, #"{"computer":"vps","reach":"refused","allowed":{"files":"yes"},"jobs":[{"command":"no id"},{"job":"j","extra":1}],"answeredAt":0,"online":true}"#)
    #expect(row.reach == .away && !row.editable, "a reach this app doesn't know is shown, never changed")
    #expect(row.status == .away(since: nil))
    #expect(row.allowed == RemoteGrant(), "a grant that doesn't read is nothing on")
    #expect(row.jobs.map(\.id) == ["j"], "a job without an id is left out")
    let empty = try decode(BotComputers.self, "{}")
    #expect(!empty.inNetwork && empty.computers.isEmpty)
}

@Test func aCloudComputersBotGetsMoreOnlyAfterItsWarning() throws {
    #expect(try decode(BotComputers.self, #"{"inNetwork":true,"cloud":true}"#).cloud)
    let row = try decode(BotComputer.self, vps)
    #expect(BotComputerChange.toggle(.shell, to: true, on: row, botId: "lead").asksMore)
    #expect(BotComputerChange.sandbox(false, on: row, botId: "lead").asksMore)
    #expect(!BotComputerChange.toggle(.files, to: false, on: row, botId: "lead").asksMore)
    #expect(!BotComputerChange.sandbox(true, on: row, botId: "lead").asksMore && !BotComputerChange.switchOff(row, botId: "lead").asksMore)
}

@Test func aChangeSendsOnlyWhatMoves() throws {
    let list = try decode(BotComputers.self, #"{"inNetwork":true,"computers":[\#(vps),\#(studio)]}"#)
    let vps = list.computers[0]

    let on = try keys(.switchOn(vps, botId: "lead", folders: ["/srv/tools"]))
    #expect(on["on"] as? Bool == true && on["files"] as? Bool == true && on["folders"] as? [String] == ["/srv/tools"])
    #expect(on["shell"] == nil && on["screen"] == nil)

    let off = try keys(.switchOff(vps, botId: "lead"))
    #expect(off.keys.sorted() == ["botId", "computer", "on"] && off["on"] as? Bool == false)

    let shell = try keys(.toggle(.shell, to: true, on: vps, botId: "lead"))
    #expect(shell.keys.sorted() == ["botId", "computer", "on", "shell"], "shell needing files is the host's rule")

    // Lowering a toggle names only it; the host turns the computer off when nothing is left on.
    let lowered = try keys(.toggle(.files, to: false, on: vps, botId: "lead"))
    #expect(lowered["files"] as? Bool == false && lowered["on"] as? Bool == true && lowered["shell"] == nil)
    let studio = list.computers[1]

    // Folders are the whole list, built from what waits for Allow first.
    #expect(BotComputerChange.adding("/srv/tools", on: vps, botId: "lead").folders == ["/srv/app", "/srv/tools"])
    #expect(BotComputerChange.adding("/srv/app", on: vps, botId: "lead").folders == ["/srv/app"])
    #expect(BotComputerChange.removing("/Users/me/site", on: studio, botId: "lead").folders == [])
    #expect(BotComputerChange.adding("/srv/x", on: vps, botId: "lead").files == nil)
}

@Test func aHostWithoutRemoteComputersHidesTheSection() {
    #expect(OtherComputersState.failure("unknown method: botComputers") == .unsupported)
    #expect(OtherComputersState.failure("vps didn't answer") == .failed("vps didn't answer"))
}

@Test func aBotComputersEventNeverRewindsTheStream() {
    guard case let .botComputers(botId) = HostClient.parseEvent(Data(#"{"type":"botComputers","botId":"lead"}"#.utf8)) else {
        Issue.record("botComputers event"); return
    }
    #expect(botId == "lead")
    #expect(HostClient.parseEvent(Data(#"{"type":"botComputers"}"#.utf8)) == nil, "one that doesn't read is dropped")
}

@Test func theScreenNamesAnotherComputersBotUsingIt() throws {
    let remote = try decode(ScreenState.self, #"{"agentBot":"lead@laptop","agentName":"lead on laptop"}"#)
    #expect(remote.agentShown { _ in nil } == "lead on laptop")
    let local = try decode(ScreenState.self, #"{"agentBot":"b1","agentName":"Coder"}"#)
    #expect(local.agentShown { $0 == "b1" ? "Coder here" : nil } == "Coder here", "a bot here by its own name")
    let older = try decode(ScreenState.self, #"{"agentBot":"gone"}"#)
    #expect(older.agentShown { _ in nil } == nil && older.agentName == nil)
    #expect(try decode(ScreenState.self, "{}").agentShown { _ in "x" } == nil, "nobody using it")
}

@Test func aThreadInAFolderOnAnotherComputerSendsItsRemote() throws {
    let remote = RemoteFolder(computer: "vps", path: "/srv/app", worktree: true)
    let setup = try #require(ThreadSetup.withBot(cwd: "/Users/me/app", model: nil, remote: remote))
    let json = try #require(JSONSerialization.jsonObject(with: JSONEncoder().encode(setup)) as? [String: Any])
    #expect(json["cwd"] == nil, "the folder is there, not here")
    #expect(json["remote"] as? [String: String] == ["computer": "vps", "path": "/srv/app"])
    #expect(ThreadSetup.withBot(cwd: nil, model: nil) == nil)
}

@Test func aTaskOnAnotherComputerShowsComputerAndPath() throws {
    let row = #"{"id":"t1","title":"Fix","status":"working","folder":"/Users/me/bot","remote":{"computer":"vps","path":"/srv/app"}}"#
    let task = try decode(WorkTask.self, row)
    #expect(task.wherePath == "vps:/srv/app")
    #expect(task.whereLine(home: "/Users/me") == WhereLine(kind: .folder, text: "vps:/srv/app", path: "vps:/srv/app"))

    let made = #"{"id":"t2","title":"Fix","status":"working","remote":{"computer":"vps","path":"/srv/app","worktree":true,"made":{"path":"/srv/app-wt","cwd":"/srv/app-wt","branch":"codync/fix"}}}"#
    let inWorktree = try decode(WorkTask.self, made)
    #expect(inWorktree.wherePath == "vps:/srv/app-wt")
    #expect(inWorktree.whereLine(home: "/Users/me") == WhereLine(kind: .branch, text: "vps:/srv/app-wt", path: "vps:/srv/app-wt"))

    let broken = try decode(WorkTask.self, #"{"id":"t3","title":"Fix","status":"working","folder":"/Users/me/x","remote":{"computer":1}}"#)
    #expect(broken.remote == nil && broken.wherePath == "/Users/me/x", "a remote that doesn't read leaves the row as it was")
}

@Test func aRemoteToolsCallNamesItsComputer() throws {
    let remote = try decode(EntryData.self, #"{"tool":{"server":"remote","name":"remote_bash","title":"Remote · Remote bash","icon":"mcp"},"input":{"computer":"vps","command":"ls"}}"#)
    #expect(remote.remoteComputer == "vps")
    let other = try decode(EntryData.self, #"{"tool":{"server":"chat","name":"add_task","title":"Add task","icon":"task"},"input":{"computer":"vps"}}"#)
    #expect(other.remoteComputer == nil, "only the remote tools ran elsewhere")
    let card = try decode(EntryData.self, #"{"title":"lead on laptop asks to use this computer: Files","actionKind":"remoteGrant","status":"pending"}"#)
    #expect(card.isGrantRequest)
    #expect(try !decode(EntryData.self, #"{"title":"Start a dev server"}"#).isGrantRequest)
}

@Test func aTypedFolderIsTakenOnlyAsAFullPathThere() {
    #expect(RemoteFolder.fullPath("  /srv/app\n") == "/srv/app")
    #expect(RemoteFolder.fullPath(#"C:\work"#) == #"C:\work"#)
    #expect(RemoteFolder.fullPath("C:/Users/me/app") == "C:/Users/me/app", "a drive letter with forward slashes")
    #expect(RemoteFolder.fullPath("~/app") == nil, "that computer doesn't expand ~")
    #expect(RemoteFolder.fullPath("srv/app") == nil)
    #expect(RemoteFolder.fullPath("  ") == nil)
}

@Test func theSandboxSwitchShowsBesideShellOnAComputerThatRunsItAndSendsOnlyItself() throws {
    let olderVps = try decode(BotComputer.self, vps)
    #expect(olderVps.allowed?.sandbox == .on, "an older computer sandboxes where it can")
    #expect(olderVps.sandboxSupport == nil && !olderVps.hasSandboxSwitch, "and doesn't take the switch")

    let shell = #"{"computer":"vps","online":true,"reach":"ready","allowed":{"files":true,"shell":true,"screen":false,"sandbox":"off","folders":["/srv/app"]},"sandboxSupport":"partial","sandboxGaps":"Unix sockets aren't limited"}"#
    let row = try decode(BotComputer.self, shell)
    #expect(row.allowed?.sandbox == .off && row.sandboxSupport == .partial && row.hasSandboxSwitch)
    #expect(row.sandboxGaps == "Unix sockets aren't limited")

    let on = try keys(.sandbox(true, on: row, botId: "lead"))
    #expect(on.keys.sorted() == ["botId", "computer", "on", "sandbox"] && on["sandbox"] as? String == "on")

    var unsupported = row
    unsupported.sandboxSupport = .unsupported
    #expect(!unsupported.hasSandboxSwitch && unsupported.runsUnsandboxed, "nothing to turn off: it says so")
    let files = BotComputer(computer: "vps", allowed: RemoteGrant(files: true, folders: ["/a"]))
    #expect(!files.hasSandboxSwitch, "only beside Shell")
}
