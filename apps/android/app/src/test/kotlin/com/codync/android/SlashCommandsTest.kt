package com.codync.android

import com.codync.android.core.AgentCommand
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.FastModeState
import com.codync.android.core.GroupFastMode
import com.codync.android.core.InstalledSkill
import org.junit.Assert.*
import org.junit.Test

class SlashCommandsTest {
    @Test fun `only a leading slash word lists commands and the bot's skills`() {
        assertEquals("ne", SlashCommands.query("/ne"))
        assertNull(SlashCommands.query("/new session"))
        assertNull(SlashCommands.query("hi /new"))
        val bot = Bot("b", "Bot", skills = listOf("review"))
        val skills = listOf(InstalledSkill("review", "Review", "Reads diffs", "src", "/p"), InstalledSkill("other", "Other", "", "src", "/q"))
        assertEquals(listOf("side", "review"), SlashCommands.list(bot, "", skills).map { it.name }.filter { it != "fast" })
        assertTrue("a bare /side fills in the question", SlashCommands.builtIn(bot, "/side")!!.fills)
        assertNull("an older host would run it as a turn", SlashCommands.builtIn(bot, "/side", hostVersion = "2.54.0"))
        assertTrue(SlashCommands.list(bot, "side", skills, hostVersion = "2.54.0").none { it.name == "side" })
        assertNull("a new session is in the bot's menu", SlashCommands.builtIn(bot, " /new "))
        assertTrue(SlashCommands.list(Bot("g", "Team", kind = "group"), "", skills).isEmpty())
    }

    /** The trigger in [marked], whose `|` is the caret. */
    private fun trigger(marked: String) = SlashTrigger.at(marked.replace("|", ""), marked.indexOf('|'))

    @Test fun `a slash after whitespace at the caret starts a trigger`() {
        assertEquals("pd", trigger("/pd|")?.query)
        assertEquals(SlashPlace.WholeDraft, trigger("/pd|")?.place)
        assertNull(trigger("|"))
        assertEquals("pd", trigger("summarize /pd|")?.query)
        assertEquals(SlashPlace.MidText, trigger("summarize /pd|")?.place)
        assertEquals("a bare / before a space", "", trigger("summarize /| this")?.query)
        assertEquals("at a line's start", "co", trigger("first line\n/co|")?.query)
        assertEquals("a leading / with text after the caret", SlashPlace.MidText, trigger("/pd| then more")?.place)
        assertNull("inside a word", trigger("this and/or| that"))
        assertNull("a URL", trigger("see https://a/b|"))
        assertNull("the caret mid-word", trigger("/pd|f"))
        assertNull("the name already ended", trigger("/pdf merge|"))
        assertNull(trigger("a //x|"))
    }

    @Test fun `picking a skill replaces the partial and puts the caret after its space`() {
        fun fill(marked: String, name: String): String {
            val (text, caret) = trigger(marked)!!.fill(name, marked.replace("|", ""))
            return text.substring(0, caret) + "|" + text.substring(caret)
        }
        assertEquals("/pdf |", fill("/pd|", "pdf"))
        assertEquals("summarize /pdf |", fill("summarize /pd|", "pdf"))
        assertEquals("the space already there", "summarize /pdf |this", fill("summarize /pd| this", "pdf"))
        assertEquals("one\n/code-review |two", fill("one\n/| two", "code-review"))
    }

    @Test fun `mid-text lists only the bot's skills`() {
        val skills = listOf(InstalledSkill("pdf", "PDF", "", "src", "/p"), InstalledSkill("code-review", "Code Review", "", "src", "/q"))
        val claude = Bot("b", "Bot", backend = "claude", skills = listOf("pdf", "code-review"), fastModeSupport = "unsupported",
            agentCommands = listOf(AgentCommand("review", "Review the changes")))
        assertEquals(listOf("side", "pdf", "code-review", "review"), SlashCommands.list(claude, "", skills).map { it.name })
        assertEquals(listOf("pdf", "code-review"), SlashCommands.list(claude, "", skills, place = SlashPlace.MidText).map { it.name })
        assertEquals("by title too", listOf("code-review"), SlashCommands.list(claude, "Review", skills, place = SlashPlace.MidText).map { it.name })
        val group = Bot("g", "Team", kind = "group", members = listOf("b"))
        assertEquals(listOf("pdf", "code-review"), SlashCommands.list(group, "", skills, listOf(claude), place = SlashPlace.MidText).map { it.name })
        assertEquals(2, SlashCommands.list(claude, "", skills, hostVersion = "2.56.3", place = SlashPlace.MidText).size)
        assertTrue("an older host reads a skill only at the start",
            SlashCommands.list(claude, "", skills, hostVersion = "2.56.2", place = SlashPlace.MidText).isEmpty())
    }

    @Test fun `a bot's agent commands follow its skills, matched by name, and fill in`() {
        val commands = listOf(AgentCommand("review", "Review the changes"), AgentCommand("compact", hint = "what to keep"))
        val skills = listOf(InstalledSkill("pdf", "PDF", "", "src", "/p"))
        val claude = Bot("b", "Bot", backend = "claude", skills = listOf("pdf"), fastModeSupport = "unsupported", agentCommands = commands)
        val list = SlashCommands.list(claude, "", skills)
        assertEquals(listOf("side", "pdf", "review", "compact"), list.map { it.name })
        assertEquals("claude", list[2].agent)
        assertTrue(list[2].fills)
        assertEquals("the hint stands in for a missing description", "what to keep", list[3].detail)
        assertEquals(listOf("review"), SlashCommands.list(claude, "rev", skills).map { it.name })
        val onFallback = claude.copy(agentStep = AgentStep(step = 1, agent = "codex"))
        assertEquals("codex", SlashCommands.list(onFallback, "rev", skills).single().agent)
        val groups = SlashCommands.groups(list)
        assertEquals("Codync's, then the agent's", listOf(null, "claude"), groups.map { it.first })
        assertEquals(listOf(listOf("side", "pdf"), listOf("review", "compact")), groups.map { g -> g.second.map { it.name } })
        val group = Bot("g", "Team", kind = "group", members = listOf("b"), agentCommands = commands)
        assertEquals("a group has no agent of its own", listOf("pdf"), SlashCommands.list(group, "", skills, listOf(claude)).map { it.name })
    }

    @Test fun `a group lists its members' Fast mode and the union of their skills`() {
        val group = Bot("g", "Team", kind = "group", members = listOf("a", "b", "c"))
        val skills = listOf(InstalledSkill("review", "Review", "", "src", "/p"), InstalledSkill("notes", "Notes", "", "src", "/q"),
            InstalledSkill("unused", "Unused", "", "src", "/r"))
        val scout = Bot("a", "Scout", skills = listOf("review"))
        val writer = Bot("b", "Writer", skills = listOf("review", "notes"))
        val plain = Bot("c", "Plain", fastModeSupport = "unsupported")
        fun fast(vararg members: Bot) = SlashCommands.list(group, "fast", skills, members.toList()).single()

        assertEquals(listOf("fast", "review", "notes"), SlashCommands.list(group, "", skills, listOf(scout, writer, plain)).map { it.name })
        assertEquals("Turn on for every bot here: faster replies and more usage", fast(scout.copy(fastMode = true), writer).detail)
        // Members without Fast mode don't count toward "on".
        assertEquals("Turn off for every bot here and return to standard speed", fast(scout.copy(fastMode = true), writer.copy(fastMode = true), plain).detail)
        val refused = fast(scout.copy(fastMode = true), writer.copy(fastMode = true, fastModeSupport = "refused", fastModeIssue = "busy"))
        assertEquals("Writer: The agent turned it off: busy. Switch it off and on to try again.", refused.detail)
        assertTrue(refused.warning)
        assertEquals("fast", SlashCommands.builtIn(group, " /fast ", listOf(scout))?.name)
        assertEquals(listOf("review"), SlashCommands.list(group, "", skills, listOf(plain, Bot("d", "Old", fastModeSupport = "unsupported",
            skills = listOf("review")))).map { it.name })
        assertNull(SlashCommands.builtIn(group, "/fast", listOf(plain)))
    }

    @Test fun `a group's Fast mode turns every member that shows it the opposite way`() {
        val on = GroupFastMode(listOf(Bot("a", fastMode = true), Bot("b", fastMode = true), Bot("c", fastModeSupport = "unsupported")))
        assertEquals(listOf("a", "b"), on.members.map { it.id })
        assertEquals(FastModeState.On, on.state)
        assertEquals(FastModeState.Off, GroupFastMode(listOf(Bot("a", fastMode = true), Bot("b"))).state)
        assertEquals(FastModeState.Off, GroupFastMode(emptyList()).state)
    }

    @Test fun `mentions start after a space, stay short, and end with a member's full name`() {
        val members = listOf(Bot("a", "Alpha"), Bot("t", "Alpha Two"))
        assertEquals("", mentionQuery("@", members))
        assertEquals("Re", mentionQuery("hi @Re", members))
        assertNull(mentionQuery("mail@host", members))
        assertNull(mentionQuery("@" + "x".repeat(25), members))
        assertNull(mentionQuery("@Alpha\nnext", members))
        assertNull("an @ and a space is ordinary text", mentionQuery("meet @ home", members))
        assertNull(mentionQuery("@alpha ", members))
        assertEquals("a longer name can still be typed", "Alpha T", mentionQuery("@Alpha T", members))
    }
}
