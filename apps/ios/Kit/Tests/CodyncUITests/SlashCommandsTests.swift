import Foundation
import SwiftUI
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func bot(_ json: String) throws -> Bot { try JSONDecoder().decode(Bot.self, from: Data(json.utf8)) }

private let installed = [("pdf", "PDF"), ("code-review", "Code Review"), ("xlsx", "xlsx")].map {
    InstalledSkill(id: $0.0, name: $0.1, description: "", source: "custom", path: "")
}

/// Codync's skill `id`, as the list shows it.
private func skill(_ id: String) -> SlashCommand {
    SlashCommand(name: id, icon: "book.pages", title: id, detail: "", action: .skill(id))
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
    #expect(SlashCommands.list(for: claude, query: "", skills: installed).map(\.name) == ["side", "new", "codync-context", "pdf", "code-review", "review"])
    #expect(SlashCommands.list(for: claude, query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
    #expect(SlashCommands.list(for: claude, query: "Review", place: .midText, skills: installed).map(\.name) == ["code-review"], "by title too")
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [claude], query: "", place: .midText, skills: installed).map(\.name) == ["pdf", "code-review"])
}

@Test func aThreadListsTheSkillsAndAgentCommandsButNotCodyncsOwn() throws {
    // A thread's box and its sent bubbles: `/side`, `/new` and `/plan` are the bot's own chat's.
    let commands = #"[{"name":"ego-browser","skill":true},{"name":"review"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: claude, query: "", skills: installed, plans: true, inThread: true).map(\.name) == ["codync-context", "pdf", "ego-browser", "review"])
    let thread = SlashCommands.list(for: claude, query: "", skills: installed, inThread: true)
    #expect(SlashCommands.capsuleWords("/ego-browser 看我的 e2b", commands: thread, later: true) == [0..<12])
}

@MainActor @Test func aThreadsBubbleReadsItsBotsCommandsNotTheThreadsId() throws {
    // The entry carries the thread's id, which names no bot: the capsule comes from the thread's bot.
    let suite = "SlashCommandsTests.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let store = BotStore(computer: Computer(id: UUID().uuidString, name: "Mac", signKey: ""),
                         storage: SharedStore.Context(accountID: UUID().uuidString, suite: suite)) { _ in FakeRemote(.ready(.direct)) }
    defer { store.retire() }
    store.bots["b"] = try bot(#"{"id":"b","backend":"claude","agentCommands":[{"name":"ego-browser","skill":true}]}"#)
    let entry = try JSONDecoder().decode(Entry.self, from: Data(#"{"id":"e1","botId":"t1","seq":1,"rev":1,"kind":"user","turn":1,"data":{"text":"/ego-browser 看我的 e2b"},"createdAt":1,"updatedAt":1}"#.utf8))
    let thread = WorkThread(botId: "b", taskId: "task", threadId: "t1")
    #expect(SlashCommands.capsuleWords("/ego-browser 看我的 e2b", commands: SlashCommands.sent(entry, in: thread, model: store), later: true) == [0..<12])
    #expect(SlashCommands.sent(entry, in: nil, model: store).isEmpty, "the thread's id names no bot")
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
    let all = SlashCommands.list(for: claude, query: "", skills: installed)
    #expect(all.map(\.name) == ["side", "new", "codync-context", "pdf", "tidy", "review", "compact"], "at the start, every command as before")
    #expect(SlashCommands.capsuleWords("fix /tidy now", commands: all, later: true) == [4..<9], "the agent's skill is a capsule anywhere")
    #expect(SlashCommands.capsuleWords("fix /compact now", commands: all, later: true).isEmpty, "its other commands only leading")
    #expect(SlashCommands.wholeCommandDeleted(old: "fix /tidy now", new: "fix /tid now", caret: 8, commands: all, later: true)! == ("fix  now", 4))
    #expect(SlashCommands.capsuleWords("/tidy this with /pdf", commands: all, later: true) == [0..<5],
            "starting it, the agent's skill is a capsule that goes as typed, so nothing after it asks")
    #expect(SlashCommands.capsuleWords("/tidy", commands: all, later: false) == [0..<5], "typed in full")
    #expect(SlashCommands.wholeCommandDeleted(old: "/tidy", new: "/tid", caret: 4, commands: all, later: true)! == ("", 0))
    #expect(SlashCommands.sentPieces("/tidy this", marks: [0..<5], commands: all).last == .text(" this"), "it leads its bubble as a capsule")
    let plugin = try bot(#"{"id":"b","backend":"claude","agentCommands":[{"name":"eli5:eli5","skill":true,"source":"plugin"}]}"#)
    let withPlugin = SlashCommands.list(for: plugin, query: "", skills: installed)
    #expect(SlashCommands.capsuleWords("/eli5:eli5 this", commands: withPlugin, later: true) == [0..<10],
            "a plugin's skill leads as one capsule, name and all")
    #expect(SlashCommands.sentPieces("/eli5:eli5 this", marks: [0..<10], commands: withPlugin).first
        == .capsule(withPlugin.first { $0.name == "eli5:eli5" }!, label: "eli5:eli5", start: 0))
    let older = try bot(#"{"id":"b","backend":"claude","agentCommands":[{"name":"tidy"}]}"#)
    #expect(SlashCommands.list(for: older, query: "", place: .midText, skills: installed).isEmpty, "a host that sends no `skill`")
}

@Test func sideQuestionSaysWhyWhereNoSandboxHoldsTheBot() throws {
    let why = "Side questions run in the OS sandbox, which can't hold this bot's agent here: no sandbox."
    let open = SlashCommands.list(for: try bot(#"{"id":"b"}"#), query: "side", skills: installed).first { $0.name == "side" }
    #expect(open?.detail == "Ask one question about the chat so far, read only, without a new turn")
    let held = SlashCommands.list(for: try bot(#"{"id":"b","sideUnavailable":"\#(why)"}"#), query: "side", skills: installed)
        .first { $0.name == "side" }
    #expect(held?.detail == why, "the host's words, as on every client")
    #expect(held?.action == .side, "sent, the host answers with the same reason")
}

@Test func builtInCommandsComeFirstThenOnlyTheBotsOwnSkills() throws {
    let offered = try bot(#"{"id":"b","skills":["pdf","code-review"],"fastModeSupport":"offered"}"#)
    #expect(SlashCommands.list(for: offered, query: "", skills: installed).map(\.name) == ["side", "new", "codync-context", "pdf", "code-review"])
    #expect(SlashCommands.list(for: offered, query: "review", skills: installed).map(\.name) == ["code-review"])
    #expect(SlashCommands.list(for: offered, query: "new", skills: installed).map(\.name) == ["new"], "the bot menu's New session, typed")
    #expect(SlashCommands.list(for: try bot(#"{"id":"b","skills":["pdf"]}"#), query: "xl", skills: installed).isEmpty)
    #expect(SlashCommands.list(for: offered, query: "fast", skills: []).isEmpty, "Fast mode is set in the model panel, not here")
}

@Test func aBotsAgentCommandsFollowItsSkillsMatchedByName() throws {
    let commands = #"[{"name":"review","description":"Review the changes"},{"name":"compact","hint":"what to keep"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"fastModeSupport":"unsupported","agentCommands":\#(commands)}"#)
    let list = SlashCommands.list(for: claude, query: "", skills: installed)
    #expect(list.map(\.name) == ["side", "new", "codync-context", "pdf", "review", "compact"])
    #expect(list[4].action == .agent(name: "review", agent: "claude", skill: false))
    #expect(list[5].detail == "what to keep", "the hint stands in for a missing description")
    #expect(SlashCommands.list(for: claude, query: "rev", skills: installed).map(\.name) == ["review"])
    let fallback = #"{"step":1,"agent":"codex","since":0}"#
    let onFallback = try bot(#"{"id":"b","backend":"claude","fastModeSupport":"unsupported","agentStep":\#(fallback),"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: onFallback, query: "rev", skills: []).first?.action == .agent(name: "review", agent: "codex", skill: false))
    let groups = SlashCommands.groups(list)
    #expect(groups.map(\.agent) == [nil, "claude"], "Codync's, then the agent's")
    #expect(groups.map { $0.commands.map(\.name) } == [["side", "new", "codync-context", "pdf"], ["review", "compact"]])
    let group = try bot(#"{"id":"g","kind":"group","members":["b"],"agentCommands":\#(commands)}"#)
    #expect(SlashCommands.list(for: group, members: [claude], query: "", skills: installed).map(\.name) == ["pdf"],
            "a group has no agent of its own")
}

@Test func aGroupListsItsMembersSkillsOnly() throws {
    let group = try bot(#"{"id":"g","kind":"group","members":["a","b","c"]}"#)
    let a = try bot(#"{"id":"a","name":"Ann","skills":["pdf"],"fastModeSupport":"offered"}"#)
    let b = try bot(#"{"id":"b","name":"Bo","skills":["xlsx","pdf"],"fastModeSupport":"offered"}"#)
    let none = try bot(#"{"id":"c","name":"Cy"}"#)
    #expect(SlashCommands.list(for: group, members: [a, b, none], query: "", skills: installed).map(\.name) == ["pdf", "xlsx"],
            "every member's skills once, no Fast mode")
    #expect(SlashCommands.list(for: group, members: [none], query: "", skills: installed).isEmpty)
    #expect(SlashCommands.builtIn(for: group, draft: "/fast") == nil, "it reaches the members as typed")
}

@Test func sendingJustABuiltInCommandRunsIt() throws {
    let offered = try bot(#"{"id":"b","fastModeSupport":"offered"}"#)
    #expect(SlashCommands.builtIn(for: offered, draft: "/new")?.action == .newSession, "a bare /new starts a new session, with no confirm")
    #expect(SlashCommands.builtIn(for: offered, draft: "/fast") == nil, "no longer a command: it reaches the agent")
    #expect(SlashCommands.builtIn(for: offered, draft: "/side")?.action == .side, "a bare /side fills in the question")
    #expect(SlashCommands.builtIn(for: offered, draft: "/codync-context")?.action == .context, "a bare /codync-context opens the sheet")
    #expect(SlashCommands.builtIn(for: offered, draft: "/context") == nil, "Claude Code's own /context stays reachable")
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [offered], query: "side", skills: []).isEmpty, "not in a group")
    #expect(SlashCommands.builtIn(for: group, draft: "/new") == nil, "a group has no session of its own")
}

@Test func planIsListedBesideSideOnlyOnAHostWithPlanThreads() throws {
    let offered = try bot(#"{"id":"b","fastModeSupport":"offered"}"#)
    #expect(SlashCommands.list(for: offered, query: "", skills: []).map(\.name) == ["side", "new", "codync-context"], "an older host has none")
    #expect(SlashCommands.list(for: offered, query: "", skills: [], plans: true).map(\.name) == ["side", "new", "codync-context", "plan"])
    #expect(SlashCommands.list(for: offered, query: "pla", skills: [], plans: true).map(\.action) == [.plan])
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan", plans: true)?.action == .plan, "a bare /plan fills in the topic")
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan") == nil, "an older host would send it to the agent")
    #expect(SlashCommands.builtIn(for: offered, draft: "/plan auth", plans: true) == nil, "with a topic it goes to the host")
    #expect(!SlashCommands.plan.isSkill)
    let group = try bot(#"{"id":"g","kind":"group","members":["b"]}"#)
    #expect(SlashCommands.list(for: group, members: [offered], query: "plan", skills: [], plans: true).isEmpty, "not in a group")
}

@Test func planStaysListedButSaysSoWhereTheChatOpensNoPlanThread() throws {
    let held = try bot(#"{"id":"b","planUnavailable":{"reason":"computer","text":"Plan mode isn't available here: no sandbox."}}"#)
    let plan = try #require(SlashCommands.list(for: held, query: "plan", skills: [], plans: true).first)
    #expect(plan.action == .plan && plan.name == "plan")
    #expect(plan.detail == "Not available here")
    #expect(SlashCommands.builtIn(for: held, draft: "/plan", plans: true)?.action == .plan, "a bare /plan says why rather than going out")
    let open = try bot(#"{"id":"b"}"#)
    #expect(SlashCommands.list(for: open, query: "plan", skills: [], plans: true).first?.detail == SlashCommands.plan.detail)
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
            SlashCommand(name: "s\($0)", icon: "bolt", title: "Skill \($0)", detail: "", action: .skill("s\($0)"))
        }
        return UIHostingController(rootView: CommandList(commands: commands, agentName: { $0 }, agentRegistry: { $0 }) { _ in })
            .sizeThatFits(in: CGSize(width: 390, height: 2000)).height
    }
    #expect(height(2) < 140, "two rows, not the 280-point cap")
    #expect(height(20) == 280)
}

@Test func anyCommandLeadingAMessageIsOneCapsuleInTheTextsRun() throws {
    let agent = #"[{"name":"gstack"},{"name":"figma:figma-use","source":"plugin"},{"name":"mcp:github:x","source":"mcp"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","skills":["pdf"],"agentCommands":\#(agent)}"#)
    let commands = SlashCommands.list(for: claude, query: "", skills: installed, plans: true)
    /// The leading capsule's symbol and label, then the rest of the text in the same run, as the bubble draws it.
    func leading(_ text: String) -> [String]? {
        let pieces = SlashCommands.sentPieces(text, marks: SlashCommands.capsuleWords(text, commands: commands, later: true), commands: commands)
        guard case let .capsule(command, label, 0) = pieces.first else { return nil }
        let rest = pieces.dropFirst().map { if case let .text(words) = $0 { words } else { "" } }.joined()
        return [command.logo ?? command.icon, label, rest]
    }
    #expect(leading("/gstack ") == ["claude", "gstack", " "], "an agent's own command shows the agent's logo")
    #expect(leading("/figma:figma-use x") == ["puzzlepiece.extension", "figma:figma-use", " x"])
    #expect(leading("/mcp:github:x") == ["point.3.connected.trianglepath.dotted", "mcp:github:x", ""])
    #expect(leading("/pdf merge these") == ["book.pages", "PDF", " merge these"])
    #expect(leading("/pdf") == ["book.pages", "PDF", ""], "a sent bubble may end at the name")
    #expect(leading("/side why?") == ["questionmark.circle", "Side\u{00A0}question", " why?"], "a title's spaces don't break")
    #expect(leading("/plan auth") == ["list.bullet.clipboard", "Plan", " auth"])
    #expect(leading("/pdf\nmerge") == ["book.pages", "PDF", "\nmerge"])
    #expect(leading("/fast ") == nil, "no longer a command")
    #expect(leading("/pd merge") == nil, "not a command")
    #expect(leading("hi /pdf") == nil)
    let long = "/pdf merge these four files into one and keep their page order as it is"
    #expect(SlashCommands.sentPieces(long, marks: [0..<4], commands: commands).count == 2,
            "the words follow the capsule in one run, so their lines wrap back under it")
}

@Test func eachAgentCommandShowsTheAgentsLogoOrTheSymbolOfItsSource() throws {
    let agent = #"[{"name":"compact"},{"name":"tidy","skill":true},{"name":"eli5:eli5","skill":true,"source":"plugin"},"#
        + #"{"name":"mcp:github:x","source":"mcp"},{"name":"old","skill":true,"source":"someday"}]"#
    let claude = try bot(#"{"id":"b","backend":"claude","agentCommands":\#(agent)}"#)
    #expect(claude.agentCommands.map(\.source) == [.command, .skill, .plugin, .mcp, .skill],
            "an older host's (or an unknown) source falls back to its skill mark")
    let icons = SlashCommands.list(for: claude, query: "", skills: []).filter { if case .agent = $0.action { true } else { false } }.map { $0.logo ?? $0.icon }
    #expect(icons == ["claude", "claude", "puzzlepiece.extension", "point.3.connected.trianglepath.dotted", "claude"],
            "the agent's own commands and skills show its logo")
}

@MainActor @Test func backspaceOnACapsuleInTheBoxTakesItWholeAndTheWordsStay() {
    var input = ComposerText(text: "/pd merge")
    #expect(input.edited(from: "/pdf merge", commands: [skill("pdf")]) == .start, "reported as a capsule taken out, leading the box")
    #expect(input.text == " merge")
    #expect(input.selection == TextSelection(insertionPoint: input.text.startIndex))
    input = ComposerText(text: "fix /tid now")
    #expect(input.edited(from: "fix /tidy now", commands: [skill("tidy")]) == .text)
    #expect(input.text == "fix  now")
    input = ComposerText(text: "fix /tid")
    #expect(input.edited(from: "fix /ti", commands: [skill("tidy")]) == nil, "typing")
    #expect(input.text == "fix /tid")
    input = ComposerText(text: "/pla auth")
    #expect(input.edited(from: "/plan auth", commands: [SlashCommands.plan]) == .start, "a leading command too")
}

@Test func backspaceAtTheEndOfASkillLaterInTheTextTakesTheWord() {
    let commands = [skill("pdf")]
    let deleted = { (old: String, new: String, later: Bool) in
        SlashCommands.wholeCommandDeleted(old: old, new: new, caret: nil, commands: commands, later: later)
    }
    let at = { (old: String, new: String, caret: Int) in
        SlashCommands.wholeCommandDeleted(old: old, new: new, caret: caret, commands: commands, later: true)
    }
    #expect(deleted("merge /pdf now", "merge /pd now", true)! == ("merge  now", 6))
    #expect(deleted("merge /pdf", "merge /pd", true)! == ("merge ", 6))
    #expect(deleted("a/pdf", "a/pd", true) == nil, "inside a word")
    #expect(deleted("/pdfs", "/pdf", true) == nil, "not a skill")
    #expect(deleted("/pdf x", "/df x", true) == nil, "not at its end")
    #expect(deleted("/pdf", "/pdfx", true) == nil, "typing")
    #expect(deleted("merge /pdf", "merge /pd", false) == nil, "a host that reads only a leading one draws no capsule there")
    #expect(deleted("/compact keep /pdf", "/compact keep /pd", true) == nil, "after the agent's own command, no capsule")
    #expect(deleted("/pdf ", "/pd", true)! == ("", 0), "its space and its end in one change: two quick backspaces")
    #expect(deleted("merge /pdf now", "merge /pdnow", true)! == ("merge now", 6))
    #expect(deleted("merge /pdf now", "merge now", true) == nil, "the whole word already gone")
    #expect(deleted("/pdf foo", "/pdfoo", true)! == ("foo", 0), "the next word starting with its last character")
    #expect(deleted("merge /pdf fix", "merge /pdfix", true)! == ("merge fix", 6))
    #expect(at("/pdf ", "/pd", 3)! == ("", 0), "the caret where the run started")
    #expect(at("/pdf foo", "/pdfoo", 3)! == ("foo", 0))
    #expect(at("/pdf f", "/pdf", 4) == nil, "the word after it backspaced: the capsule stays")
    #expect(at("/pdf foo", "/pdfoo", 4) == nil, "` f` backspaced after the capsule, not its end")
    #expect(at("/pdf /pdf", "/pdf", 4) == nil, "the second one selected and deleted: the first stays")
}

@MainActor @Test func theFieldsCaretSaysWhichRunWent() {
    var input = ComposerText(text: "/pdf")
    input.selection = TextSelection(insertionPoint: input.text.endIndex)
    #expect(input.edited(from: "/pdf f", commands: [skill("pdf")]) == nil, "two backspaces of the next word")
    #expect(input.text == "/pdf")
    input = ComposerText(text: "/pd")
    input.selection = TextSelection(insertionPoint: input.text.endIndex)
    #expect(input.edited(from: "/pdf ", commands: [skill("pdf")]) == .start)
    #expect(input.text.isEmpty)
}

@Test func aSentMessageMarksTheCommandsWhereTheyAct() throws {
    let commands = [skill("pdf"), SlashCommands.plan]
    #expect(SlashCommands.capsuleWords("/pdf merge\nthen /pdf and/pdf /pdfx", commands: commands, later: true) == [0..<4, 16..<20])
    #expect(SlashCommands.capsuleWords("use /pdf now", commands: commands, later: true) == [4..<8])
    #expect(SlashCommands.capsuleWords("/compact keep /pdf", commands: commands, later: true).isEmpty, "an unknown command leading it goes as typed")
    #expect(SlashCommands.capsuleWords("/pdf with /pdf", commands: commands, later: false) == [0..<4], "the host's words: only a leading one")
    #expect(SlashCommands.capsuleWords("/plan the /pdf work", commands: commands, later: true) == [0..<5],
            "a built-in leading it: a capsule, and no skill after it")
    #expect(SlashCommands.capsuleWords("now /plan it", commands: commands, later: true).isEmpty, "a command later in the text stays text")
    #expect(SlashCommands.capsuleWords("/pdf then /plan", commands: commands, later: true) == [0..<4])
}
