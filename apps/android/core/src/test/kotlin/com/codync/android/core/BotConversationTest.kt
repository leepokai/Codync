package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    private fun notice(data: String) =
        Entry("n", 1, "miles", rev = 1, kind = "notice", data = WireJson.parseToJsonElement(data) as JsonObject)
    private fun link(state: RoundState? = null, bot: String? = null, name: String = "Dex", work: Boolean = false, brought: Boolean = false) =
        ConversationLink("c", name, bot, state = state, work = work, brought = brought)

    @Test fun `a finished task still points to approval on its report page until answered`() {
        val task = link(RoundState.Done, work = true)
        assertTrue(task.capsuleState(Bot("c", "Dex", waiting = 1)).attention)
        assertEquals("Done", task.capsuleState(Bot("c", "Dex", waiting = 0)).label)
    }

    @Test fun `a capsule says how its round stands in one word, waiting for the user where a card there does`() {
        fun words(state: RoundState?, waiting: Int = 0) = link(state).capsuleState(Bot("c", "Miles \u21c4 Dex", kind = "group", waiting = waiting)).label
        assertEquals(listOf("Waiting", "Answered", "Nothing to add", "Failed", "Done", "Stopped"),
            listOf("waiting", "answered", "passed", "failed", "done", "stopped").map { words(RoundState.of(it)) })
        assertEquals("Waiting for you", words(RoundState.Waiting, waiting = 1))
        assertEquals("over: the card is of a later round", "Answered", words(RoundState.Answered, waiting = 1))
        assertTrue(link(RoundState.Failed).capsuleState(null).failed)
        assertFalse(link(RoundState.Stopped).capsuleState(null).failed)
        assertNull(words(RoundState.of("a word of a newer host")))
    }

    @Test fun `only a talk that is over and brought nothing folds away`() {
        assertTrue(link(RoundState.Answered).foldsAway)
        assertTrue(link(RoundState.Failed).foldsAway)
        assertFalse(link(RoundState.Answered, brought = true).foldsAway)
        assertFalse(link(RoundState.Waiting).foldsAway)
        assertFalse(link(RoundState.Done, work = true).foldsAway)
    }

    @Test fun `a notice and words the host put in a thread are capsules, the user's own words never`() {
        val full = notice("""{"conversationAnchor":"r2","conversation":{"id":"c","name":"Dex","bot":"dex","app":{"label":"Linear"},
            "topic":"Friday launch","state":"answered","level":"ask","brought":true}}""")
        assertEquals(ConversationLink("c", "Dex", "dex", "Linear", "Friday launch", RoundState.Answered, HeldLevel.Ask, brought = true), full.conversationLink)
        assertEquals("r2", full.conversationAnchor)
        val alone = notice("""{"conversation":{"id":null,"name":"Backups","state":"failed","level":"allow","work":true,"words":"It stopped."}}""")
        assertEquals("Allow is never written out",
            ConversationLink(null, "Backups", state = RoundState.Failed, work = true, words = "It stopped."), alone.conversationLink)
        assertEquals("Dex", notice("""{"from":"host","conversation":{"id":"c","name":"Dex"}}""").copy(kind = "user").conversationLink?.name)
        assertNull(full.copy(kind = "user").conversationLink)
        assertNull(notice("""{"text":"Shipped"}""").conversationLink)
    }

    @Test fun `the other side shows its bot's mark, a thread of the reader's own bot a thread's`() {
        val bots = listOf(Bot("a", "Ada"), Bot("b", "Bo"))
        fun mark(link: ConversationLink) = link.mark("a", bots)
        assertEquals(ConversationMark.Avatar(bots[1]), mark(link(bot = "b", name = "Bo")))
        assertEquals("in a thread: its bot", ConversationMark.Avatar(bots[0]), mark(link(bot = "a", name = "Ada")))
        assertEquals(ConversationMark.Thread, mark(link(bot = "a", name = "Fix login")))
        assertEquals(ConversationMark.Thread, mark(link(bot = "b", work = true)))
        assertNull("on another computer", mark(link()))
    }

    @Test fun `a page says where a round begins and what a side handed on`() {
        val round = notice("""{"text":"","style":"round","round":{"n":3,"topic":"Login page","state":"done","level":"auto","open":false,"work":true,
            "carries":[{"n":1,"topic":"Progress","state":"answered"},{"n":2,"topic":null,"state":null}]}}""")
        assertEquals(RoundInfo("Login page", RoundState.Done, HeldLevel.Auto, listOf(CarriedRound("Progress", RoundState.Answered), CarriedRound(null, null))), round.round)
        assertNull(round.conversationLink)
        val handed = notice("""{"conclusion":{"home":"b","to":"Bo","topic":"Login","text":"Renew it early.","level":"allow","foldable":true}}""")
        assertEquals(Conclusion("Bo", "Renew it early.", null, foldable = true), handed.conclusion)
        assertEquals(Conclusion(null, "Fine.", null, foldable = false),
            notice("""{"conclusion":{"home":"b","to":null,"text":"Fine.","level":"allow"}}""").conclusion)
        assertNull(handed.round)
        assertNull(notice("""{"text":"Fine."}""").conclusion)
    }

    @Test fun `a conversation survives the mirror's re-encoding`() {
        val bot = Bot("c", "Miles \u21c4 Reviewer", kind = "group", members = listOf("miles"),
            conversation = BotConversation(ConversationPeer("reviewer@desk", "Reviewer")))
        assertEquals(bot, WireJson.decodeFromString(Bot.serializer(), WireJson.encodeToString(Bot.serializer(), bot)))
    }

    /** iOS `bothSidesAreNamedAsTheOtherMaySeeThemUnderTheirBots`. */
    @Test fun `both sides are named as the other may see them under their bots`() {
        val threads = listOf(ConversationThread("t1", "1", "Fix login", "a"), ConversationThread("t2", "2", "Secret roadmap", "a"))
        fun talk(members: List<String>, conversation: BotConversation) = Bot("c", "An old name", kind = "group", members = members, conversation = conversation)
        val login = Party("t1", "Fix login", "a")
        val siblings = talk(listOf("t1", "t2"), BotConversation(threads = threads, sides = listOf(login, Party("t2", "Linear thread 2", "a"))))
        assertEquals("Fix login \u21c4 Linear thread 2", siblings.talkName)
        assertFalse(siblings.hasTwoBots)
        assertFalse(talk(listOf("a", "t1"), BotConversation(threads = threads)).hasTwoBots)
        assertTrue(talk(listOf("a", "b"), BotConversation()).hasTwoBots)
        val ada = Party("a", "Ada", "a")
        val remote = BotConversation(peer = ConversationPeer("x@laptop", "X on laptop"), sides = listOf(ada, Party("x@laptop", "X on laptop")))
        assertEquals("Ada \u21c4 X on laptop", talk(listOf("a"), remote).talkName)
        val three = BotConversation(threads = threads, sides = listOf(ada, Party("b", "Bo", "b"), login))
        assertEquals("Ada, Bo, Fix login", talk(listOf("a", "b", "t1"), three).talkName)
        assertEquals("a group has its own name", "An old name", talk(listOf("a", "b"), BotConversation()).talkName)
    }

    @Test fun `a capsule of several leaves the words to each of them, but for what none of them says`() {
        val both = listOf(Asked("a", "Ada", state = RoundState.Answered), Asked("b", "Bo", state = RoundState.Waiting))
        fun stands(state: RoundState, waiting: Int = 0) = link(state).copy(with = both).capsuleState(Bot("c", "Ada, Bo", kind = "group", waiting = waiting))
        assertNull(stands(RoundState.Waiting).label)
        assertFalse(stands(RoundState.Waiting).waiting)
        assertEquals("Waiting for you", stands(RoundState.Waiting, waiting = 1).label)
        assertEquals("Stopped", stands(RoundState.Stopped).label)
        assertEquals(Several(both, more = 0, answered = 1), both.several())
        val five = both + both + Asked("e", "Eve")
        assertEquals(Several(five.take(3), more = 2, answered = 2), five.several())
    }

    @Test fun `a capsule names each of several it leads to, and a group's says it is one`() {
        val several = notice("""{"conversation":{"id":"c","name":"Bo, Cy","state":"waiting","with":[{"id":"b","name":"Bo","bot":"b","state":"answered"},{"id":"t1","name":"Fix login","bot":"a","state":null}]}}""")
        assertEquals(listOf(Asked("b", "Bo", "b", RoundState.Answered), Asked("t1", "Fix login", "a")), several.conversationLink?.with)
        assertEquals(false, several.conversationLink?.group)
        val group = notice("""{"conversation":{"id":"g","name":"Release room","bot":null,"group":true}}""")
        assertEquals(ConversationLink("g", "Release room", group = true), group.conversationLink)
    }

    @Test fun `a message names whom it asks where more than two talk`() {
        val asks = notice("""{"request":{"to":[{"id":"b","name":"Bo","bot":"b","state":"waiting"}]}}""")
        fun page(vararg ids: String) = Bot("c", kind = "group", conversation = BotConversation(sides = ids.map { Party(it, it) }))
        assertEquals(emptyList<Asked>(), page("a", "b").askedBy(asks))
        assertEquals(listOf(Asked("b", "Bo", "b", RoundState.Waiting)), page("a", "b", "c").askedBy(asks))
        assertEquals("a group", 1, Bot("g", kind = "group").askedBy(asks).size)
        assertEquals(emptyList<Asked>(), Bot("g", kind = "group").askedBy(notice("{}")))
    }

    @Test fun `a group's row says who answers now and who sums up`() {
        val row = """{"id":"g","kind":"group","answering":[{"id":"a","name":"Ada","bot":"a","working":true,"sumsUp":false,"activity":"Thinking","startedAt":5,"needsYou":true},
            {"id":"b","name":"Bo","bot":"b","working":false,"sumsUp":true}]}"""
        assertEquals(listOf(Answering("a", "Ada", "a", working = true, activity = "Thinking", startedAt = 5, needsYou = true), Answering("b", "Bo", "b", sumsUp = true)),
            WireJson.decodeFromString(Bot.serializer(), row).answering)
    }
}
