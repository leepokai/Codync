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
    #expect(SlashCommands.list(for: claude, query: "", skills: installed).map(\.name) == ["fast", "side", "pdf", "code-review", "review"])
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
    #expect(SlashCommands.list(for: claude, query: "Review", place: .midText, skills: installed).map(\.name) == ["code-review"], "by title too")
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [claude], query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed, hostVersion: "2.56.3").count == 2)
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed, hostVersion: "2.56.2").isEmpty,
            "an older host reads a skill only at the start")
}

@Test func builtInCommandsComeFirstThenOnlyTheBotsOwnSkills() throws {
    let offered = try bot(#"{"id":"b","skills":["pdf","code-review"],"fastModeSupport":"offered"}"#)
    #expect(SlashCommands.list(for: offered, query: "", skills: installed).map(\.name) == ["fast", "side", "pdf", "code-review"])
    #expect(SlashCommands.list(for: offered, query: "review", skills: installed).map(\.name) == ["code-review"])
    #expect(SlashCommands.list(for: offered, query: "new", skills: installed).isEmpty, "a new session is in the bot's menu")
    #expect(SlashCommands.list(for: try bot(#"{"id":"b","skills":["pdf"]}"#), query: "xl", skills: installed).isEmpty)
    #expect(SlashCommands.list(for: try bot(#"{"id":"b"}"#), query: "", skills: []).map(\.name) == ["fast", "side"], "offered until the agent says otherwise")
    #expect(SlashCommands.list(for: try bot(#"{"id":"b","fastModeSupport":"unsupported"}"#), query: "", skills: []).map(\.name) == ["side"], "no Fast mode on offer")
}

@Test func aBotsAgentCommandsFollowItsSkillsMatchedByName() throws {
    let commands = #"[{"name":"review","description":"Review the changes"},{"name":"compact","hint":"what to keep"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"fastModeSupport":"unsupported","agentCommands":\#(commands)}"#)
    let list = SlashCommands.list(for: claude, query: "", skills: installed)
    #expect(list.map(\.name) == ["side", "pdf", "review", "compact"])
    #expect(list[2].action == .agent(name: "review", agent: "claude"))
    #expect(list[3].detail == "what to keep", "the hint stands in for a missing description")
    #expect(SlashCommands.list(for: claude, query: "rev", skills: installed).map(\.name) == ["review"])
    let fallback = #"{"step":1,"agent":"codex","since":0}"#
    let onFallback = try bot(#"{"id":"b","backend":"claude","fastModeSupport":"unsupported","agentStep":\#(fallback),"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: onFallback, query: "rev", skills: []).first?.action == .agent(name: "review", agent: "codex"))
    let groups = SlashCommands.groups(list)
    #expect(groups.map(\.agent) == [nil, "claude"], "Codync's, then the agent's")
    #expect(groups.map { $0.commands.map(\.name) } == [["side", "pdf"], ["review", "compact"]])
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
    #expect(SlashCommands.builtIn(for: offered, draft: "/new") == nil, "reaches the agent as typed")
    #expect(SlashCommands.builtIn(for: offered, draft: "/fast please") == nil)
    #expect(SlashCommands.builtIn(for: try bot(#"{"id":"b","fastModeSupport":"unsupported"}"#), draft: "/fast") == nil, "without Fast mode it reaches the agent")
    #expect(SlashCommands.builtIn(for: offered, draft: "/side")?.action == .side, "a bare /side fills in the question")
    #expect(SlashCommands.builtIn(for: offered, draft: "/side", hostVersion: "2.54.0") == nil, "an older host would run it as a turn")
    #expect(SlashCommands.list(for: offered, query: "side", skills: [], hostVersion: "2.54.0").isEmpty)
    #expect(SlashCommands.builtIn(for: offered, draft: "/side", hostVersion: "2.55.0")?.action == .side)
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [offered], query: "side", skills: []).isEmpty, "not in a group")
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
