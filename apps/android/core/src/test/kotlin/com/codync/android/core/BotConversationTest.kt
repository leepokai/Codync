package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    private fun notice(data: String) =
        Entry("n", 1, "miles", rev = 1, kind = "notice", data = WireJson.parseToJsonElement(data) as JsonObject)
    private fun link(state: RoundState? = null, bot: String? = null, name: String = "Dex", work: Boolean = false, brought: Boolean = false) =
        ConversationLink("c", name, bot, state = state, work = work, brought = brought)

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
        fun sides(bot: Bot) = bot.sides { mapOf("a" to "Ada", "b" to "Bo")[it] }?.toList()?.map { it.name to it.bot }
        val siblings = talk(listOf("t1", "t2"), BotConversation(threads = threads, counterparts = mapOf("t1" to "Linear thread 2", "t2" to "Fix login")))
        assertEquals(listOf("Fix login" to "a", "Linear thread 2" to "a"), sides(siblings))
        assertFalse(siblings.hasTwoBots)
        assertFalse(talk(listOf("a", "t1"), BotConversation(threads = threads)).hasTwoBots)
        assertTrue(talk(listOf("a", "b"), BotConversation()).hasTwoBots)
        val remote = BotConversation(peer = ConversationPeer("x@laptop", "X on laptop"))
        assertEquals(listOf("Ada" to "a", "X on laptop" to null), sides(talk(listOf("a"), remote)))
        assertNull("an older host names only the pair", sides(talk(listOf("a", "b"), BotConversation())))
    }
}
