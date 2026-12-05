import Foundation
import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }

private let installed = [("pdf", "PDF"), ("code-review", "Code Review"), ("xlsx", "xlsx")].map {
    InstalledSkill(id: $0.0, name: $0.1, description: "", source: "custom", path: "")
}

@Test func aLeadingSlashOpensTheListUntilTheNameEnds() {
    #expect(SlashCommands.query("/") == "")
    #expect(SlashCommands.query("/pd") == "pd")
    #expect(SlashCommands.query("/pdf merge") == nil)
    #expect(SlashCommands.query("hi /pdf") == nil)
}

/// The trigger in `marked`, whose `|` is the caret.
private func trigger(_ marked: String) -> SlashTrigger? {
    let text = marked.replacingOccurrences(of: "|", with: "")
    return SlashTrigger(text, caret: text.index(text.startIndex, offsetBy: marked.distance(from: marked.startIndex, to: marked.firstIndex(of: "|")!)))
}

@Test func aSlashAfterWhitespaceAtTheCaretStartsATrigger() {
    #expect(trigger("/pd|")?.query == "pd")
    #expect(trigger("/pd|")?.place == .wholeDraft)
    #expect(trigger("|") == nil)
    #expect(trigger("summarize /pd|")?.query == "pd")
    #expect(trigger("summarize /pd|")?.place == .midText)
    #expect(trigger("summarize /| this")?.query == "", "a bare / before a space")
    #expect(trigger("first line\n/co|")?.query == "co", "at a line's start")
    #expect(trigger("/pd| then more")?.place == .midText, "a leading / with text after the caret")
    #expect(trigger("this and/or| that") == nil, "inside a word")
    #expect(trigger("see https://a/b|") == nil, "a URL")
    #expect(trigger("/pd|f") == nil, "the caret mid-word")
    #expect(trigger("/pdf merge|") == nil, "the name already ended")
    #expect(trigger("a //x|") == nil)
}

@Test func pickingASkillReplacesThePartialAndPutsTheCaretAfterItsSpace() throws {
    func fill(_ marked: String, _ name: String) throws -> String {
        let text = marked.replacingOccurrences(of: "|", with: "")
        let filled = try #require(trigger(marked)).fill(name, in: text)
        var shown = filled.text
        shown.insert("|", at: filled.caret)
        return shown
    }
    #expect(try fill("/pd|", "pdf") == "/pdf |")
    #expect(try fill("summarize /pd|", "pdf") == "summarize /pdf |")
    #expect(try fill("summarize /pd| this", "pdf") == "summarize /pdf |this", "the space already there")
    #expect(try fill("one\n/| two", "code-review") == "one\n/code-review |two")
}

@Test func midTextListsOnlyTheBotsSkills() throws {
    let commands = #"[{"name":"review","description":"Review the changes"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf","code-review"],"fastModeSupport":"offered","agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: claude, query: "", skills: installed).map(\.name) == ["fast", "side", "new", "pdf", "code-review", "review"])
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
    #expect(SlashCommands.list(for: claude, query: "Review", place: .midText, skills: installed).map(\.name) == ["code-review"], "by title too")
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [claude], query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed, hostVersion: "2.57.1").count == 2)
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed, hostVersion: "2.56.2").isEmpty,
            "an older host reads a skill only at the start")
}

@Test func midTextListsTheAgentsOwnSkillsButNotItsCommands() throws {
    let commands = #"[{"name":"tidy","description":"Tidy up the text","skill":true},{"name":"review"},{"name":"compact"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"agentCommands":\#(commands)}"#)
    let mid = SlashCommands.list(for: claude, query: "", place: .midText, skills: installed)
    #expect(mid.map(\.name) == ["pdf", "tidy"])
    #expect(mid.last?.action == .agent(name: "tidy", agent: "claude", skill: true), "listed under the agent's heading, filled in as typed")
    #expect(SlashCommands.groups(mid).map(\.agent) == [nil, "claude"])
    #expect(SlashCommands.list(for: claude, query: "ti", place: .midText, skills: installed).map(\.name) == ["tidy"])
    #expect(SlashCommands.list(for: claude, query: "comp", place: .midText, skills: installed).isEmpty, "/compact only at the start")
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed, hostVersion: "2.56.2").isEmpty)
    let all = SlashCommands.list(for: claude, query: "", skills: installed)
    #expect(all.map(\.name) == ["fast", "side", "new", "pdf", "tidy", "review", "compact"], "at the start, every command as before")
    #expect(SlashCommands.skills(in: all) == ChipSkills(codync: ["pdf"], agent: ["tidy"]), "the agent's skill is a chip; its commands stay text")
    #expect(SlashCommands.skillWords("fix /tidy now", skills: SlashCommands.skills(in: all), later: true) == [4..<9])
    #expect(SlashCommands.wholeSkillDeleted(old: "fix /tidy now", new: "fix /tid now", skills: SlashCommands.skills(in: all), later: true)! == ("fix  now", 4))
    #expect(SlashCommands.skillWords("/tidy this with /pdf", skills: SlashCommands.skills(in: all), later: true) == [0..<5],
            "starting it, the agent's skill is a chip that goes as typed, so nothing after it asks")
    #expect(SlashCommands.skillWords("/tidy", skills: SlashCommands.skills(in: all), later: false) == [0..<5], "typed in full")
    #expect(SlashCommands.wholeSkillDeleted(old: "/tidy", new: "/tid", skills: SlashCommands.skills(in: all), later: true)! == ("", 0))
    #expect(SlashCommands.chip("/tidy this", commands: all)?.rest == "this", "it leads its bubble as a chip")
    let plugin = try bot(#"{"id":"b","backend":"claude","agentCommands":[{"name":"eli5:eli5","skill":true}]}"#)
    let withPlugin = SlashCommands.list(for: plugin, query: "", skills: installed)
    #expect(SlashCommands.skillWords("/eli5:eli5 this", skills: SlashCommands.skills(in: withPlugin), later: true) == [0..<10],
            "a plugin's skill leads as one chip, name and all")
    #expect(SlashCommands.chip("/eli5:eli5 this", commands: withPlugin)?.rest == "this")
    let older = try bot(#"{"id":"b","backend":"claude","agentCommands":[{"name":"tidy"}]}"#)
    #expect(SlashCommands.list(for: older, query: "", place: .midText, skills: installed).isEmpty, "a host that sends no `skill`")
}

@Test func builtInCommandsComeFirstThenOnlyTheBotsOwnSkills() throws {
    let offered = try bot(#"{"id":"b","skills":["pdf","code-review"],"fastModeSupport":"offered"}"#)
    #expect(SlashCommands.list(for: offered, query: "", skills: installed).map(\.name) == ["fast", "side", "new", "pdf", "code-review"])
    #expect(SlashCommands.list(for: offered, query: "review", skills: installed).map(\.name) == ["code-review"])
    #expect(SlashCommands.list(for: offered, query: "new", skills: installed).map(\.name) == ["new"], "the bot menu's New session, typed")
    #expect(SlashCommands.list(for: try bot(#"{"id":"b","skills":["pdf"]}"#), query: "xl", skills: installed).isEmpty)
    #expect(SlashCommands.list(for: try bot(#"{"id":"b"}"#), query: "", skills: []).map(\.name) == ["fast", "side", "new"], "offered until the agent says otherwise")
    #expect(SlashCommands.list(for: try bot(#"{"id":"b","fastModeSupport":"unsupported"}"#), query: "", skills: []).map(\.name) == ["side", "new"], "no Fast mode on offer")
}

@Test func aBotsAgentCommandsFollowItsSkillsMatchedByName() throws {
    let commands = #"[{"name":"review","description":"Review the changes"},{"name":"compact","hint":"what to keep"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"fastModeSupport":"unsupported","agentCommands":\#(commands)}"#)
    let list = SlashCommands.list(for: claude, query: "", skills: installed)
    #expect(list.map(\.name) == ["side", "new", "pdf", "review", "compact"])
    #expect(list[3].action == .agent(name: "review", agent: "claude", skill: false))
    #expect(list[4].detail == "what to keep", "the hint stands in for a missing description")
    #expect(SlashCommands.list(for: claude, query: "rev", skills: installed).map(\.name) == ["review"])
    let fallback = #"{"step":1,"agent":"codex","since":0}"#
    let onFallback = try bot(#"{"id":"b","backend":"claude","fastModeSupport":"unsupported","agentStep":\#(fallback),"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: onFallback, query: "rev", skills: []).first?.action == .agent(name: "review", agent: "codex", skill: false))
    let groups = SlashCommands.groups(list)
    #expect(groups.map(\.agent) == [nil, "claude"], "Codync's, then the agent's")
    #expect(groups.map { $0.commands.map(\.name) } == [["side", "new", "pdf"], ["review", "compact"]])
    let group = try bot(#"{"id":"g","kind":"group","members":["b"],"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: group, members: [claude], query: "", skills: installed).map(\.name) == ["pdf"],
            "a group has no agent of its own")
}

@Test func aGroupListsItsMembersFastModeAndTheirSkills() throws {
    let group = try bot(#"{"id":"g","kind":"group","members":["a","b","c"]}"#)
    let a = try bot(#"{"id":"a","name":"Ann","skills":["pdf"],"fastModeSupport":"offered"}"#)
    let b = try bot(#"{"id":"b","name":"Bo","skills":["xlsx","pdf"],"fastModeSupport":"offered"}"#)
    let none = try bot(#"{"id":"c","name":"Cy","fastModeSupport":"unsupported"}"#)
    let list = SlashCommands.list(for: group, members: [a, b, none], query: "", skills: installed)
    #expect(list.map(\.name) == ["fast", "pdf", "xlsx"], "Fast mode, then every member's skills once")
    #expect(list.first?.detail == "Turn on for every bot here: faster replies and more usage")
    let skilledOnly = try bot(#"{"id":"d","skills":["code-review"],"fastModeSupport":"unsupported"}"#)
    #expect(SlashCommands.list(for: group, members: [none, skilledOnly], query: "", skills: installed).map(\.name) == ["code-review"],
            "no member shows Fast mode: only skills")
    #expect(SlashCommands.list(for: group, members: [none], query: "", skills: installed).isEmpty)
    #expect(SlashCommands.builtIn(for: group, members: [a, b], draft: "/fast")?.action == .fast)
    #expect(SlashCommands.builtIn(for: group, members: [none], draft: "/fast") == nil)
}

@Test func aGroupsFastModeIsOnOnlyWhenEveryMemberShowingItHasItOn() throws {
    let on = try bot(#"{"id":"a","name":"Ann","fastMode":true,"fastModeSupport":"offered"}"#)
    let off = try bot(#"{"id":"b","name":"Bo","fastModeSupport":"offered"}"#)
    let hidden = try bot(#"{"id":"c","fastModeSupport":"unsupported"}"#)
    let refused = try bot(#"{"id":"d","name":"Di","fastMode":true,"fastModeSupport":"refused","fastModeIssue":"requires extra usage"}"#)
    #expect(GroupFastMode([on, off]).state == .off)
    #expect(GroupFastMode([on, hidden]).state == .on, "members that don't show it don't count")
    #expect(GroupFastMode([on, hidden]).members.map(\.id) == ["a"])
    #expect(GroupFastMode([on, hidden]).detail == "Turn off for every bot here and return to standard speed")
    #expect(GroupFastMode([on, refused]).state == .refused)
    #expect(GroupFastMode([on, refused]).detail.hasPrefix("Di: The agent turned it off: requires extra usage"))
    #expect(GroupFastMode([hidden]).state == .off)
    let group = try bot(#"{"id":"g","kind":"group","members":["a","d"]}"#)
    #expect(SlashCommands.list(for: group, members: [on, refused], query: "", skills: []).first?.warning == true)
}

@Test func sendingJustABuiltInCommandRunsIt() throws {
    let offered = try bot(#"{"id":"b","fastModeSupport":"offered"}"#)
    #expect(SlashCommands.builtIn(for: offered, draft: "/fast ")?.action == .fast)
    #expect(SlashCommands.builtIn(for: offered, draft: "/new")?.action == .newSession, "a bare /new starts a new session, with no confirm")
    #expect(SlashCommands.builtIn(for: offered, draft: "/fast please") == nil)
    #expect(SlashCommands.builtIn(for: try bot(#"{"id":"b","fastModeSupport":"unsupported"}"#), draft: "/fast") == nil, "without Fast mode it reaches the agent")
    #expect(SlashCommands.builtIn(for: offered, draft: "/side")?.action == .side, "a bare /side fills in the question")
    #expect(SlashCommands.builtIn(for: offered, draft: "/side", hostVersion: "2.54.0") == nil, "an older host would run it as a turn")
    #expect(SlashCommands.list(for: offered, query: "side", skills: [], hostVersion: "2.54.0").isEmpty)
    #expect(SlashCommands.builtIn(for: offered, draft: "/new", hostVersion: "2.57.2") == nil,
            "an older host draws no divider: the menu's New session, with its confirm")
    #expect(SlashCommands.builtIn(for: offered, draft: "/new", hostVersion: "2.57.3")?.action == .newSession)
    #expect(SlashCommands.builtIn(for: offered, draft: "/side", hostVersion: "2.55.0")?.action == .side)
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [offered], query: "side", skills: []).isEmpty, "not in a group")
    #expect(SlashCommands.builtIn(for: group, members: [offered], draft: "/new") == nil, "a group has no session of its own")
}

@Test func planIsListedBesideSideOnlyOnAHostWithPlanThreads() throws {
    let offered = try bot(#"{"id":"b","fastModeSupport":"offered"}"#)
    #expect(SlashCommands.list(for: offered, query: "", skills: []).map(\.name) == ["fast", "side", "new"], "an older host has none")
    #expect(SlashCommands.list(for: offered, query: "", skills: [], plans: true).map(\.name) == ["fast", "side", "new", "plan"])
    #expect(SlashCommands.list(for: offered, query: "pla", skills: [], plans: true).map(\.action) == [.plan])
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan", plans: true)?.action == .plan, "a bare /plan fills in the topic")
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan") == nil, "an older host would send it to the agent")
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan auth", plans: true) == nil, "with a topic it goes to the host")
    #expect(!SlashCommands.plan.isSkill)
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [offered], query: "plan", skills: [], plans: true).isEmpty, "not in a group")
}

@Test func aMentionStartsAfterASpaceAndAFullNameEndsIt() throws {
    let members = [try bot(#"{"id":"a","name":"Alpha"}"#), try bot(#"{"id":"t","name":"Alpha Two"}"#)]
    #expect(mentionQuery("@", members: members) == "")
    #expect(mentionQuery("hi @Re", members: members) == "Re")
    #expect(mentionQuery("mail@host", members: members) == nil)
    #expect(mentionQuery("@" + String(repeating: "x", count: 25), members: members) == nil)
    #expect(mentionQuery("@Alpha\nnext", members: members) == nil)
    #expect(mentionQuery("meet @ home", members: members) == nil, "an @ and a space is ordinary text")
    #expect(mentionQuery("@alpha ", members: members) == nil)
    #expect(mentionQuery("@Alpha T", members: members) == "Alpha T", "a longer name can still be typed")
}

@MainActor @Test func theCommandListHugsItsRowsAndScrollsPastItsCap() {
    func height(_ count: Int) -> CGFloat {
        let commands = (0..<count).map {
            SlashCommand(name: "s\($0)", icon: "bolt", title: "Skill \($0)", detail: "", warning: false, action: .skill("s\($0)"))
        }
        return UIHostingController(rootView: CommandList(commands: commands, agentRegistry: { $0 }, agentName: { $0 }) { _ in })
            .sizeThatFits(in: CGSize(width: 390, height: 2000)).height
    }
    #expect(height(2) < 140, "two rows, not the 280-point cap")
    #expect(height(20) == 280)
}

@Test func aLeadingSkillIsOneChipAndTheTextStaysAsTyped() throws {
    let gstack = #"[{"name":"gstack","description":""}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"fastModeSupport":"offered","agentCommands":\#(gstack)}"#)
    let commands = SlashCommands.list(for: claude, query: "", skills: installed)
    func chip(_ text: String) -> [String]? { SlashCommands.chip(text, commands: commands).map { [$0.command.name, $0.rest] } }
    #expect(chip("/gstack ") == nil, "an agent's own command stays text")
    #expect(chip("/pdf merge these") == ["pdf", "merge these"])
    #expect(chip("/pdf") == ["pdf", ""], "a sent bubble may end at the name")
    #expect(chip("/side why?") == nil, "so does a side question")
    #expect(chip("/fast ") == nil, "Fast mode runs, never sits in the box")
    #expect(chip("/pd merge") == nil, "not a command")
    #expect(chip("/pdf\nmerge") == nil, "only the space the list fills in")
    #expect(chip("hi /pdf") == nil)
    let parts = try #require(SlashCommands.chip("/pdf  a", commands: commands))
    #expect("/\(parts.command.name) \(parts.rest)" == "/pdf  a", "the chip and the rest make the text again")
}

@MainActor @Test func backspaceOnAChipInTheBoxTakesItWholeAndTheWordsStay() {
    var input = ComposerText(text: "/pd merge")
    #expect(input.edited(from: "/pdf merge", skills: ["pdf"], later: true) == .start, "reported as a chip taken out, leading the box")
    #expect(input.text == " merge")
    #expect(input.selection == TextSelection(insertionPoint: input.text.startIndex))
    input = ComposerText(text: "fix /tid now")
    #expect(input.edited(from: "fix /tidy now", skills: ["tidy"], later: true) == .text)
    #expect(input.text == "fix  now")
    input = ComposerText(text: "fix /tid")
    #expect(input.edited(from: "fix /ti", skills: ["tidy"], later: true) == nil, "typing")
    #expect(input.text == "fix /tid")
}

@Test func backspaceAtTheEndOfASkillLaterInTheTextTakesTheWord() {
    let skills: ChipSkills = ["pdf"]
    let deleted = { (old: String, new: String, later: Bool) in SlashCommands.wholeSkillDeleted(old: old, new: new, skills: skills, later: later) }
    #expect(deleted("merge /pdf now", "merge /pd now", true)! == ("merge  now", 6))
    #expect(deleted("merge /pdf", "merge /pd", true)! == ("merge ", 6))
    #expect(deleted("a/pdf", "a/pd", true) == nil, "inside a word")
    #expect(deleted("/pdfs", "/pdf", true) == nil, "not a skill")
    #expect(deleted("/pdf x", "/df x", true) == nil, "not at its end")
    #expect(deleted("/pdf", "/pdfx", true) == nil, "typing")
    #expect(deleted("merge /pdf", "merge /pd", false) == nil, "a host that reads only a leading one draws no chip there")
    #expect(deleted("/compact keep /pdf", "/compact keep /pd", true) == nil, "after the agent's own command, no chip")
}

@Test func aSentMessageMarksTheSkillsItNamesAsTheHostReadsThem() {
    let skills: ChipSkills = ["pdf"]
    #expect(SlashCommands.skillWords("/pdf merge\nthen /pdf and/pdf /pdfx", skills: skills, later: true) == [0..<4, 16..<20])
    #expect(SlashCommands.skillWords("use /pdf now", skills: skills, later: true) == [4..<8])
    #expect(SlashCommands.skillWords("/compact keep /pdf", skills: skills, later: true).isEmpty, "the agent's own command goes as typed")
    #expect(SlashCommands.skillWords("/pdf with /pdf", skills: skills, later: false) == [0..<4], "the host's words: only a leading one")
}
