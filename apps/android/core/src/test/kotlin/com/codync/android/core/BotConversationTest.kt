package com.codync.android.core

import kotlinx.serialization.json.JsonObject
import org.junit.Assert.*
import org.junit.Test

class BotConversationTest {
    @Test fun `same bot thread labels depend on the viewing lane`() {
        val room = talk().copy(conversation = BotConversation(counterparts = mapOf("miles" to "#1425 docs", "t" to "Tests")))
        val relay = notice("""{"from":"host","conversation":{"id":"c","name":"Bot","status":"completed"}}""").copy(kind = "user")
        assertEquals("c", relay.conversationId)
        assertEquals("#1425 docs", says(relay, talk = room).name)
        assertEquals("Tests", says(relay.copy(botId = "t"), talk = room).name)
        assertNull(link("completed").copy(kind = "user").conversationId)
    }

    private fun notice(data: String) =
        Entry("n", 1, "miles", rev = 1, kind = "notice", data = WireJson.parseToJsonElement(data) as JsonObject)
    private fun link(status: String, more: String = "") = notice("""{"conversation":{"id":"c","name":"Dex","status":"$status"$more}}""")
    private fun talk(waiting: Int = 0) =
        Bot("c", "Miles \u21c4 Dex", kind = "group", waiting = waiting, conversation = BotConversation(level = "auto"))
    private fun says(vararg run: Entry, talk: Bot? = null) = conversationCapsule(run.toList(), talk)

    @Test fun `a capsule says which way it went and what is still open`() {
        val asked = link("sent", ""","incoming":true""")
        assertEquals("From", says(asked).lead)
        assertEquals("Messaged", says(link("completed")).lead)
        assertEquals("{count} messages with", says(link("completed"), asked).lead)
        assertEquals("Working", says(link("completed"), link("sent")).state)
        assertEquals("Waiting for you", says(link("sent"), talk = talk(waiting = 1)).state)
        assertNull(says(link("completed"), talk = talk(waiting = 1)).state)
        assertTrue(says(link("failed"), link("completed")).failed)
        val stopped = says(link("cancelled"))
        assertEquals(Pair("Stopped", false), Pair(stopped.state, stopped.failed))
        val stoppedWork = says(link("cancelled", ""","lead":"handedOut""""))
        assertEquals(Pair("Stopped", false), Pair(stoppedWork.state, stoppedWork.failed))
        assertEquals(HeldLevel.Auto, says(link("completed"), talk = talk()).level)
        val mine = says(link("completed", ""","lead":"asked","incoming":false"""))
        assertEquals(listOf("Asked", "Answered"), listOf(mine.lead, mine.state))
        // An old bot-to-bot record is a plain notice.
        assertNull(notice("""{"text":"Messaged Dex"}""").conversationId)
    }

    @Test fun `a side on another computer is named apart from it`() {
        val peer = ConversationPeer("lead@laptop", "Lead on laptop", label = "Lead", place = "laptop")
        val far = says(link("completed"), talk = Bot("c", "Miles \u21c4 Lead", kind = "group", conversation = BotConversation(peer)))
        assertEquals(listOf("Lead", "laptop"), listOf(far.name, far.place))
        assertNull(says(link("completed"), talk = talk()).place)
    }

    @Test fun `handed out work stands as its task and what it settled on closes the capsule`() {
        val handed = link("completed", ""","lead":"handedOut"""")
        val stands = says(handed, link("failed", ""","lead":"asked","incoming":true"""))
        assertEquals(Triple("Handed out", false, null), Triple(stands.lead, stands.failed, stands.state))
        val settled = notice("""{"conclusion":{"conversation":"c","from":"Dex","text":"Fine.","level":"ask"}}""")
        val done = says(handed, settled, talk = talk())
        assertEquals(Triple("Done", HeldLevel.Ask, "Fine."), Triple(done.state, done.level, done.conclusion?.text))
        assertTrue(listOf(handed).joinedBy(settled))
        assertFalse(listOf(handed, settled).joinedBy(handed))
        val alone = notice("""{"conclusion":{"conversation":"","from":"Dex","text":"Fine.","level":"allow"}}""")
        assertNotNull(alone.conversationId)
        assertFalse(listOf(alone).joinedBy(alone))
    }

    @Test fun `settled it says what it was about in place of its leading words`() {
        val settled = notice("""{"conclusion":{"conversation":"c","from":"Dex","topic":"Friday launch","text":"Fine.","level":"ask"}}""")
        val done = says(link("completed"), settled, talk = talk())
        assertEquals(Triple(null, "Friday launch", "Settled"), Triple(done.lead, done.topic, done.state))
        assertEquals("still going on, as before", "Messaged", says(link("sent"), settled).lead)
        // Handed out work is named by its task, and says how that ended.
        val work = says(link("completed", ""","lead":"handedOut""""), settled)
        assertEquals(Triple(null, null, "Done"), Triple(work.lead, work.topic, work.state))
        val alone = notice("""{"conclusion":{"conversation":"","from":"Backups","topic":null,"text":"It stopped.","level":"allow","failed":true}}""")
        assertEquals(listOf("Failed", null), listOf(says(alone).state, says(alone).conclusion?.topic))
    }

    @Test fun `a capsule opens its page at what it settled on`() {
        val assigned = notice("""{"conversationAnchor":"assignment","conversation":{"id":"c","name":"Dex","status":"completed"}}""")
        fun settled(anchor: String) = notice("""{"conversationAnchor":$anchor,"conclusion":{"conversation":"c","from":"Dex","text":"Fine.","level":"allow"}}""")
        assertEquals("assignment", says(assigned).anchor)
        assertEquals("no card there", "assignment", says(assigned, settled("null")).anchor)
        assertEquals("answer", says(assigned, settled("\"answer\"")).anchor)
    }

    @Test fun `both sides of one exchange share a card which says again only what differs`() {
        val message = notice("""{"text":"Fine.","reports":[
            {"home":"a","to":"Ada","from":"Bo","topic":"Backups","level":"allow","text":" Fine. ","through":4,"foldable":true},
            {"home":"b","to":"Bo","delivery":"history","topic":"Backups","level":"allow","text":"Mine.","through":4},
            {"home":"a","to":"Ada","from":"Bo","topic":null,"level":"ask","text":"Later.","through":9,"failed":true},
            {"home":"b","to":"Bo","topic":"Schedule","level":"ask","text":"Mine.","through":9}]}""")
        val (first, second) = message.conclusionCards
        assertEquals(listOf(4L to "Backups", 9L to "Schedule"), message.conclusionCards.map { it.through to it.topic })
        assertEquals("Allow is never written out", listOf(true to null, false to null), first.parts.map { it.same to it.level })
        assertEquals(listOf(null, null), first.parts.map { it.topic })
        assertEquals(listOf(true to false, false to true), first.parts.map { it.report.foldable to it.report.historyOnly })
        assertEquals(listOf(false, true), listOf(first.failed, second.failed))
        assertEquals("held on both sides, each says so", listOf(HeldLevel.Ask, HeldLevel.Ask), second.parts.map { it.level })
        assertTrue(notice("""{"text":"Fine.","reports":null}""").conclusionCards.isEmpty())
        val inPlace = Conclusion("", "Bo", "Fine.", "ask", to = "Ada", topic = "Schedule").card(failed = true)
        assertEquals(listOf("Schedule", true, "Ada", HeldLevel.Ask), listOf(inPlace.topic, inPlace.failed, inPlace.parts[0].report.to, inPlace.parts[0].level))
    }

    @Test fun `a capsule shows the mark of the side it names`() {
        // In thread `t` of Miles, unless [lane] says otherwise.
        fun side(members: List<String>, more: String, lane: String = "t", peer: ConversationPeer? = null) =
            talk().copy(members = members, conversation = BotConversation(peer)).otherSide(listOf(link("completed", more).copy(botId = lane)), "miles")
        val asked = ""","lead":"asked""""
        val answer = ""","incoming":true"""
        assertEquals("the bot's own chat", "dex", side(listOf("miles", "dex"), "", lane = "miles"))
        assertEquals("its own bot's chat", "miles", side(listOf("miles", "t"), asked))
        assertEquals("another thread", "u", side(listOf("t", "u"), answer))
        assertEquals("another bot", "dex", side(listOf("dex", "t"), ""))
        // Not a side itself: the conversation its task came from, where its own bot answers.
        assertEquals("miles", side(listOf("dex", "miles"), asked))
        assertEquals("miles", side(listOf("dex", "miles"), answer))
        assertEquals("what its bot wrote for it", "dex", side(listOf("miles", "dex"), ""))
        assertEquals("an outside app's thread", "dex", side(listOf("dex"), answer, peer = ConversationPeer("app:cursor", "Cursor")))
        assertNull("a bot on another computer", side(listOf("miles"), answer, peer = ConversationPeer("dex@desk", "Dex")))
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
