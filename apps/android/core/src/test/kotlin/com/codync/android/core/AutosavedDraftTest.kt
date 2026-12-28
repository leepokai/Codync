package com.codync.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AutosavedDraftTest {
    private val bot = BotDraft.from(Bot("b", "Lead", model = "sonnet"))

    @Test fun `a setting changed back while its save is out stays, and is sent once that save lands`() {
        val on = bot.copy(notify = true)
        val out = AutosavedDraft(bot).copy(draft = on).sending(bot)!!
        assertEquals(on, out.draft)
        val undone = out.copy(draft = bot).followed(on)
        assertEquals("the echo, before the answer", bot, undone.draft)
        val landed = undone.landed(on)
        assertEquals("the answer", bot, landed.draft)
        val again = landed.sending(on)!!
        assertEquals(bot, again.draft)
        assertNull("nothing left to save", again.landed(bot).sending(bot))
    }

    @Test fun `a limit changed back while its save is out stays`() {
        val (five, nine) = listOf(5, 9).map { bot.copy(limits = mapOf("groupRounds" to Limit(true, it), "waitingTasks" to Limit(true, it))) }
        val changed = five.copy(limits = five.limits!! + ("groupRounds" to Limit(true, 9)))
        val out = AutosavedDraft(five).copy(draft = changed).sending(five)!!
        assertEquals(mapOf("groupRounds" to Limit(true, 5), "waitingTasks" to Limit(true, 9)), out.copy(draft = five).landed(nine).draft.limits)
    }

    @Test fun `a change made elsewhere while a save is out shows, and is not saved over`() {
        val out = AutosavedDraft(bot).copy(draft = bot.copy(notify = true)).sending(bot)!!
        val both = bot.copy(model = "opus", notify = true)
        val landed = out.followed(bot.copy(model = "opus")).landed(both)
        assertEquals(both, landed.draft)
        assertNull(landed.sending(both))
        assertEquals("a field whose save landed follows the host again", false, landed.followed(both.copy(notify = false)).draft.notify)
    }

    @Test fun `a refused save leaves the edit in the form, and undoing it sends nothing`() {
        val refused = AutosavedDraft(bot).copy(draft = bot.copy(notify = true)).sending(bot)!!.landed(null)
        assertEquals(true, refused.draft.notify)
        assertNull(refused.copy(draft = bot).sending(bot))
    }

    @Test fun `a form that opened before the bot changed sends nothing by itself`() {
        assertNull(AutosavedDraft(bot).sending(bot.copy(backend = "codex")))
    }
}
