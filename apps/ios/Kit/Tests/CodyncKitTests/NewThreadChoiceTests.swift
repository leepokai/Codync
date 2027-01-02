import CodyncKit
import Foundation
import Testing

private let laptop = ComputerID("laptop"), mini = ComputerID("mini")
private func reference(_ bot: String, on computer: ComputerID = laptop) -> BotReference { BotReference(accountId: nil, computerId: computer, botId: bot) }

@Suite struct NewThreadChoiceTests {
    @Test func aNewThreadOpensAsTheLastOneWasWhileThatCanStart() {
        let bots = [reference("scout"), reference("pacer", on: mini)]
        func first(_ last: NewThreadChoice?, plains: [ComputerID] = [laptop, mini], lead: BotReference? = nil, bots: [BotReference] = bots) -> NewThreadChoice? {
            .first(last: last, bots: bots, lead: lead, plains: plains)
        }
        let pacer = NewThreadChoice(computerId: mini, botId: "pacer", cwd: "/p/pace", place: .worktree)
        #expect(first(pacer) == pacer)
        let onMini = NewThreadChoice(computerId: mini, cwd: "/p/notes")
        #expect(first(onMini) == onMini)
        // Its bot is gone, or its computer can't: no bot on the first that can.
        #expect(first(NewThreadChoice(computerId: laptop, botId: "pacer")) == NewThreadChoice(computerId: laptop))
        #expect(first(onMini, plains: [laptop]) == NewThreadChoice(computerId: laptop))
        // Where every computer needs a bot: the lead, else the first.
        #expect(first(nil, plains: [], lead: reference("pacer", on: mini)) == NewThreadChoice(computerId: mini, botId: "pacer"))
        #expect(first(nil, plains: []) == NewThreadChoice(computerId: laptop, botId: "scout"))
        #expect(first(pacer, plains: [], bots: []) == nil)
    }

    @Test func aThreadNamesItsPlaceOnlyWhereItsProjectIsARepository() throws {
        let bot = try bot(#""cwd":"/h/b1","projects":["/p/app","/p/notes"],"projectGitRepos":[true,false],"worktreeMode":"always""#)
        var choice = NewThreadChoice(computerId: laptop, botId: "b1")
        #expect(bot.offersPlace(for: choice) && bot.place(for: choice) == .worktree, "its default project, as the bot's mode has it")
        #expect(bot.setup(for: choice, takesPlace: true) == nil, "nothing picked, nothing sent")
        choice.place = .here
        #expect(bot.setup(for: choice, takesPlace: true) == ThreadSetup(place: .here))
        #expect(bot.setup(for: choice, takesPlace: false) == nil, "an older computer isn't sent one")
        choice.cwd = "/p/notes"
        #expect(!bot.offersPlace(for: choice) && bot.setup(for: choice, takesPlace: true) == ThreadSetup(cwd: "/p/notes"))
        choice.remote = RemoteFolder(computer: "vps", path: "/srv/app")
        choice.cwd = nil
        choice.place = nil
        #expect(bot.offersPlace(for: choice) && bot.place(for: choice) == .here, "in the folder itself there unless a worktree is picked")
        choice.place = .worktree
        #expect(bot.setup(for: choice, takesPlace: true)?.place == .worktree)
    }

    @Test func sideBySideNamesNoPlaceUntilOneIsPicked() throws {
        let choice = NewThreadChoice(computerId: laptop, botId: "b1")
        #expect(try bot(#""projects":["/p/app"],"projectGitRepos":[true],"worktreeMode":"sideBySide""#).place(for: choice) == nil)
        #expect(try bot(#""projects":["/p/app"],"projectGitRepos":[true],"worktreeMode":"off""#).place(for: choice) == .here)
    }

    @Test func thePickedModelStaysWhileTheBotsThreadsStartOnItsAgent() throws {
        let opus = ThreadSetup.Model(id: "opus"), sonnet = ThreadSetup.Model(id: "sonnet")
        let bot = try bot(#""backend":"claude","model":"opus""#)
        var choice = NewThreadChoice(computerId: laptop, botId: "b1")
        #expect(bot.pick(for: choice).model == opus)
        choice.model = ThreadPick(login: AgentLogin(backend: "claude"), model: sonnet)
        #expect(bot.pick(for: choice).model == sonnet && bot.setup(for: choice, takesPlace: true) == ThreadSetup(model: sonnet))
        choice.model?.model = opus
        #expect(bot.setup(for: choice, takesPlace: true) == nil, "the bot's own model isn't sent")
        choice.model = ThreadPick(login: AgentLogin(backend: "codex"), model: ThreadSetup.Model(id: "gpt-5"))
        #expect(bot.pick(for: choice).model == opus, "picked for an agent its threads no longer start on")
    }

    @Test func theBotsOwnModelPickedKeepsNoneSoTheNextThreadFollowsTheBot() throws {
        let opus = ThreadSetup.Model(id: "opus"), sonnet = ThreadSetup.Model(id: "sonnet")
        let onOpus = try bot(#""backend":"claude","model":"opus""#), choice = NewThreadChoice(computerId: laptop, botId: "b1", cwd: "/p/app")
        let other = onOpus.choosing(sonnet, in: choice)
        #expect(onOpus.pick(for: other) == ThreadPick(login: AgentLogin(backend: "claude"), model: sonnet))
        let back = onOpus.choosing(opus, in: other)
        #expect(back == choice)
        let onHaiku = try bot(#""backend":"claude","model":"haiku""#)
        #expect(onHaiku.pick(for: back).model.id == "haiku" && onHaiku.setup(for: back, takesPlace: true) == ThreadSetup(cwd: "/p/app"))
    }

    @Test func withoutABotItRunsOnWhatWasPickedElseAsTheLastOneThere() {
        let claude = ThreadPick(login: AgentLogin(backend: "claude"), model: ThreadSetup.Model(id: nil))
        let gpt = ThreadPick(login: AgentLogin(backend: "codex", loginProfile: "work"), model: ThreadSetup.Model(id: "gpt-5", options: ["effort": "high"]))
        let plan = ThreadSetup.Approval(mode: "plan"), open = NewThreadChoice(computerId: laptop, cwd: "/p/notes")
        let last = ThreadSetup(backend: "codex", loginProfile: "work", model: gpt.model, approval: plan)
        #expect(open.plainPick(last: nil, first: claude) == claude && open.plainApproval(last: nil) == nil)
        #expect(open.plainPick(last: last, first: claude) == gpt && open.plainApproval(last: last) == plan)
        let picked = open.choosing(claude, approval: nil)
        #expect(picked.plainPick(last: last, first: gpt) == claude && picked.plainApproval(last: last) == nil, "the last one's mode was its agent's")
        #expect(picked.forNext == open, "the computer keeps it, for its other devices too")
        let withBot = NewThreadChoice(computerId: laptop, botId: "b1", model: gpt)
        #expect(withBot.forNext == withBot)
    }

    @Test func eachAccountKeepsItsLastNewThread() throws {
        let suite = "CodyncTests.\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let alice = SharedStore.Context(accountID: "user_alice", suite: suite), bob = SharedStore.Context(accountID: "user_bob", suite: suite)
        let choice = NewThreadChoice(computerId: laptop, botId: "scout", cwd: "/p/pace", place: .worktree,
                                     model: ThreadPick(login: AgentLogin(backend: "claude", loginProfile: "work"), model: ThreadSetup.Model(id: "opus", options: ["effort": "high"])))
        alice.lastNewThread = choice
        #expect(SharedStore.Context(accountID: "user_alice", suite: suite).lastNewThread == choice && bob.lastNewThread == nil)
        alice.erase()
        #expect(alice.lastNewThread == nil)
    }

    private func bot(_ fields: String) throws -> Bot {
        try JSONDecoder().decode(Bot.self, from: Data(#"{"id":"b1","name":"Scout",\#(fields)}"#.utf8))
    }
}
