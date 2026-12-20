package com.codync.android

import com.codync.android.core.AgentCommand
import com.codync.android.core.AgentStep
import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.Entry
import com.codync.android.core.InstalledSkill
import com.codync.android.core.PlanUnavailable
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.*
import org.junit.Test

class SlashCommandsTest {
    /** Codync's skill [id], as the list shows it. */
    private fun skill(id: String) = SlashCommand(id, "book.pages", id, "", id)
    private val plan = SlashCommand("plan", "list.bullet.clipboard", "Plan", "")

    @Test fun `side question says why where no OS sandbox holds the bot`() {
        val why = "Side questions run in the OS sandbox, which can't hold this bot's agent here: no sandbox."
        val open = SlashCommands.list(Bot("b", "Bot"), "side", emptyList()).first { it.name == "side" }
        assertEquals("Ask one question about the chat so far, read only, without a new turn", open.detail)
        val held = SlashCommands.list(Bot("b", "Bot", sideUnavailable = why), "side", emptyList()).first { it.name == "side" }
        assertEquals("the host's words, as on every client", why, held.detail)
    }

    @Test fun `only a leading slash word lists commands and the bot's skills`() {
        assertEquals("ne", SlashCommands.query("/ne"))
        assertNull(SlashCommands.query("/new session"))
        assertNull(SlashCommands.query("hi /new"))
        val bot = Bot("b", "Bot", skills = listOf("review"))
        val skills = listOf(InstalledSkill("review", "Review", "Reads diffs", "src", "/p"), InstalledSkill("other", "Other", "", "src", "/q"))
        assertEquals("no Fast mode: the model panel sets it", listOf("side", "new", "codync-context", "review"), SlashCommands.list(bot, "", skills).map { it.name })
        assertFalse("a bare /side fills in the question", SlashCommands.builtIn(bot, "/side")!!.newSession)
        assertNull("/fast reaches the agent as typed", SlashCommands.builtIn(bot, "/fast"))
        assertTrue("a bare /new starts a new session, with no confirm", SlashCommands.builtIn(bot, " /new ")!!.newSession)
        assertNull("a group has no session of its own", SlashCommands.builtIn(Bot("g", "Team", kind = "group"), "/new"))
        assertTrue(SlashCommands.list(Bot("g", "Team", kind = "group"), "", skills).isEmpty())
        assertTrue("a bare /codync-context opens the sheet", SlashCommands.builtIn(bot, "/codync-context")!!.context)
        assertNull("Claude Code's /context stays the agent's", SlashCommands.builtIn(bot, "/context"))
        assertNull("a group has no Context sheet of its own", SlashCommands.builtIn(Bot("g", "Team", kind = "group"), "/codync-context"))
    }

    @Test fun `plan is listed beside side, only in a bot's own chat on a host with plan threads`() {
        val bot = Bot("b", "Bot")
        assertTrue("an older host doesn't get it", SlashCommands.list(bot, "", emptyList()).none { it.name == "plan" })
        assertNull(SlashCommands.builtIn(bot, "/plan"))
        assertEquals(listOf("side", "new", "codync-context", "plan"), SlashCommands.list(bot, "", emptyList(), planThreads = true).map { it.name })
        assertFalse("a bare /plan fills in the topic", SlashCommands.builtIn(bot, "/plan", planThreads = true)!!.newSession)
        assertEquals(listOf("plan"), SlashCommands.list(bot, "pl", emptyList(), planThreads = true).map { it.name })
        assertTrue("a group opens none", SlashCommands.list(Bot("g", "Team", kind = "group"), "", emptyList(), planThreads = true).none { it.name == "plan" })
        assertTrue("no skill mid-text", SlashCommands.list(bot, "pl", emptyList(), place = SlashPlace.MidText, planThreads = true).isEmpty())
    }

    @Test fun `plan stays listed but says so where the chat opens no plan thread`() {
        val held = Bot("b", "Bot", planUnavailable = PlanUnavailable("computer", "Plan mode isn't available here: no sandbox."))
        val plan = SlashCommands.list(held, "plan", emptyList(), planThreads = true).single()
        assertEquals(SlashCommands.HELD_BACK_PLAN, plan)
        assertEquals("Not available here", plan.detail)
        assertEquals("a bare /plan says why rather than going out", SlashCommands.HELD_BACK_PLAN, SlashCommands.builtIn(held, "/plan", planThreads = true))
        assertEquals(SlashCommands.PLAN_COMMAND, SlashCommands.list(Bot("b", "Bot"), "plan", emptyList(), planThreads = true).single())
    }

    @Test fun `a thread lists the skills and the agent's commands, not Codync's own, and its bubbles draw them`() {
        val commands = listOf(AgentCommand("ego-browser", skill = true), AgentCommand("review"))
        val skills = listOf(InstalledSkill("pdf", "PDF", "", "src", "/p"))
        val claude = Bot("b", "Bot", backend = "claude", skills = listOf("pdf"), agentCommands = commands)
        val thread = SlashCommands.list(claude, "", skills, planThreads = true, inThread = true)
        assertEquals("/side, /new and /plan are the bot's own chat's", listOf("codync-context", "pdf", "ego-browser", "review"), thread.map { it.name })
        assertTrue("a bare /codync-context opens the sheet", SlashCommands.builtIn(claude, "/codync-context", inThread = true)!!.context)
        assertNull("a group has no Context sheet of its own", SlashCommands.builtIn(Bot("g", "Team", kind = "group"), "/codync-context", inThread = true))
        assertEquals(listOf(0 until 12), SlashCommands.capsuleWords("/ego-browser 看我的 e2b", thread, later = true))
    }

    @Test fun `a thread's bubble reads its bot's commands, not the thread's id the entry carries`() {
        val claude = Bot("b", "Bot", backend = "claude", agentCommands = listOf(AgentCommand("ego-browser", skill = true)))
        val entry = Entry("e1", 1, "thread-1", 1, "user", data = buildJsonObject { put("text", "/ego-browser 看我的 e2b") })
        val marks = sentCommands(entry, claude, AppState(Computer("fixture", "Studio", "fixture")), inThread = true)
        assertEquals("ego-browser", marks.firstOrNull { it.range.first == 0 }?.command?.name)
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
        assertEquals(listOf("side", "new", "codync-context", "pdf", "code-review", "review"), SlashCommands.list(claude, "", skills).map { it.name })
        assertEquals(listOf("pdf", "code-review"), SlashCommands.list(claude, "", skills, place = SlashPlace.MidText).map { it.name })
        assertEquals("by title too", listOf("code-review"), SlashCommands.list(claude, "Review", skills, place = SlashPlace.MidText).map { it.name })
        val group = Bot("g", "Team", kind = "group", members = listOf("b"))
        assertEquals(listOf("pdf", "code-review"), SlashCommands.list(group, "", skills, listOf(claude), place = SlashPlace.MidText).map { it.name })
    }

    @Test fun `a bot's agent commands follow its skills, matched by name, and fill in`() {
        val commands = listOf(AgentCommand("review", "Review the changes"), AgentCommand("compact", hint = "what to keep"))
        val skills = listOf(InstalledSkill("pdf", "PDF", "", "src", "/p"))
        val claude = Bot("b", "Bot", backend = "claude", skills = listOf("pdf"), fastModeSupport = "unsupported", agentCommands = commands)
        val list = SlashCommands.list(claude, "", skills)
        assertEquals(listOf("side", "new", "codync-context", "pdf", "review", "compact"), list.map { it.name })
        assertEquals("claude", list[4].agent)
        assertEquals("the agent's own command shows its logo", "claude", list[4].logo)
        assertEquals("the hint stands in for a missing description", "what to keep", list[5].detail)
        assertEquals(listOf("review"), SlashCommands.list(claude, "rev", skills).map { it.name })
        val onFallback = claude.copy(agentStep = AgentStep(step = 1, agent = "codex"))
        assertEquals("codex", SlashCommands.list(onFallback, "rev", skills).single().agent)
        val groups = SlashCommands.groups(list)
        assertEquals("Codync's, then the agent's", listOf(null, "claude"), groups.map { it.first })
        assertEquals(listOf(listOf("side", "new", "codync-context", "pdf"), listOf("review", "compact")), groups.map { g -> g.second.map { it.name } })
        val group = Bot("g", "Team", kind = "group", members = listOf("b"), agentCommands = commands)
        assertEquals("a group has no agent of its own", listOf("pdf"), SlashCommands.list(group, "", skills, listOf(claude)).map { it.name })
    }

    @Test fun `a group lists the union of its members' skills, no Fast mode`() {
        val group = Bot("g", "Team", kind = "group", members = listOf("a", "b", "c"))
        val skills = listOf(InstalledSkill("review", "Review", "", "src", "/p"), InstalledSkill("notes", "Notes", "", "src", "/q"),
            InstalledSkill("unused", "Unused", "", "src", "/r"))
        val scout = Bot("a", "Scout", skills = listOf("review"))
        val writer = Bot("b", "Writer", skills = listOf("review", "notes"))
        val plain = Bot("c", "Plain")
        assertEquals(listOf("review", "notes"), SlashCommands.list(group, "", skills, listOf(scout, writer, plain)).map { it.name })
        assertTrue(SlashCommands.list(group, "", skills, listOf(plain)).isEmpty())
        assertNull(SlashCommands.builtIn(group, "/fast"))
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

    @Test fun `any command leading the text is one capsule in the text's run`() {
        val skills = listOf(InstalledSkill("pdf", "PDF", "PDFs", "src", "/p"))
        val bot = Bot("b", "Bot", backend = "claude", skills = listOf("pdf"), agentCommands = listOf(AgentCommand("gstack", ""),
            AgentCommand("figma:figma-use", sourceName = "plugin"), AgentCommand("mcp:github:x", sourceName = "mcp")))
        val commands = SlashCommands.list(bot, "", skills, planThreads = true)
        /** The leading capsule's symbol and label, then the rest of the text in the same run, as the bubble draws it. */
        fun leading(text: String): List<String>? {
            val pieces = SlashCommands.sentPieces(text, SlashCommands.marks(text, commands, later = true))
            val first = pieces.firstOrNull() as? SentPiece.Capsule ?: return null
            if (first.start != 0) return null
            val rest = pieces.drop(1).joinToString("") { (it as? SentPiece.Words)?.text ?: "" }
            return listOf(first.command.logo ?: first.command.icon, first.label, rest)
        }
        assertEquals("an agent's own command shows the agent's logo", listOf("claude", "gstack", " "), leading("/gstack "))
        assertEquals(listOf("puzzlepiece.extension", "figma:figma-use", " x"), leading("/figma:figma-use x"))
        assertEquals(listOf("point.3.connected.trianglepath.dotted", "mcp:github:x", ""), leading("/mcp:github:x"))
        assertEquals(listOf("book.pages", "PDF", " merge these"), leading("/pdf merge these"))
        assertEquals("a sent bubble may end at the name", listOf("book.pages", "PDF", ""), leading("/pdf"))
        assertEquals("a title's spaces don't break", listOf("questionmark.circle", "Side\u00A0question", " why?"), leading("/side why?"))
        assertEquals(listOf("list.bullet.clipboard", "Plan", " auth"), leading("/plan auth"))
        assertEquals(listOf("book.pages", "PDF", "\nmerge"), leading("/pdf\nmerge"))
        assertNull("no longer a command", leading("/fast "))
        assertNull("not a command", leading("/pd merge"))
        assertNull(leading("hi /pdf"))
        val long = "/pdf merge these four files into one and keep their page order as it is"
        assertEquals("the words follow the capsule in one run, so their lines wrap back under it", 2,
            SlashCommands.sentPieces(long, SlashCommands.marks(long, commands, later = true)).size)
    }

    @Test fun `each agent command shows the agent's logo or the symbol of its source`() {
        val bot = Bot("b", "Bot", backend = "claude", agentCommands = listOf(AgentCommand("compact"), AgentCommand("tidy", skill = true),
            AgentCommand("eli5:eli5", skill = true, sourceName = "plugin"), AgentCommand("mcp:github:x", sourceName = "mcp")))
        assertEquals(listOf("claude", "claude", "puzzlepiece.extension", "point.3.connected.trianglepath.dotted"),
            SlashCommands.list(bot, "", emptyList()).filter { it.agent != null }.map { it.logo ?: it.icon })
    }

    @Test fun `backspace at the end of a capsule takes the whole command`() {
        val commands = listOf(skill("pdf"), SlashCommand("tidy", "doc.text", "tidy", "", "tidy", agent = "claude"), plan)
        fun deleted(old: String, new: String, later: Boolean = true) = SlashCommands.wholeCommandDeleted(old, new, null, commands, later)
        fun at(old: String, new: String, caret: Int) = SlashCommands.wholeCommandDeleted(old, new, caret, commands, later = true)
        assertEquals("merge  now" to 6, deleted("merge /pdf now", "merge /pd now"))
        assertEquals("merge " to 6, deleted("merge /pdf", "merge /pd"))
        assertEquals("a leading one too", " merge" to 0, deleted("/pdf merge", "/pd merge"))
        assertEquals("an agent's skill", "fix  now" to 4, deleted("fix /tidy now", "fix /tid now"))
        assertEquals("leading, an agent's skill is a capsule too", " x" to 0, deleted("/tidy x", "/tid x"))
        assertEquals("so is a leading built-in", " auth" to 0, deleted("/plan auth", "/pla auth"))
        assertNull("a built-in later in the text is text", deleted("x /plan", "x /pla"))
        assertNull("inside a word", deleted("a/pdf", "a/pd"))
        assertNull("not a command", deleted("/pdfs", "/pdf"))
        assertNull("not at its end", deleted("/pdf x", "/df x"))
        assertNull("after an unknown command, no capsule", deleted("/compact /pdf", "/compact /pd"))
        assertNull("an older host: only a leading one", deleted("x /pdf", "x /pd", later = false))
        assertEquals(" x" to 0, deleted("/pdf x", "/pd x", later = false))
        assertEquals("its space and its end in one change: two quick backspaces", "" to 0, deleted("/pdf ", "/pd"))
        assertEquals("merge now" to 6, deleted("merge /pdf now", "merge /pdnow"))
        assertNull("the whole word already gone", deleted("merge /pdf now", "merge now"))
        assertEquals("the next word starting with its last character", "foo" to 0, deleted("/pdf foo", "/pdfoo"))
        assertEquals("merge fix" to 6, deleted("merge /pdf fix", "merge /pdfix"))
        assertEquals("the caret where the run started", "" to 0, at("/pdf ", "/pd", 3))
        assertEquals("foo" to 0, at("/pdf foo", "/pdfoo", 3))
        assertNull("the word after it backspaced: the capsule stays", at("/pdf f", "/pdf", 4))
        assertNull("` f` backspaced after the capsule, not its end", at("/pdf foo", "/pdfoo", 4))
        assertNull("the second one selected and deleted: the first stays", at("/pdf /pdf", "/pdf", 4))
    }

    @Test fun `mid-text lists the agent's own skills under its heading, never its other commands`() {
        val skills = listOf(InstalledSkill("pdf", "PDF", "", "src", "/p"))
        val bot = Bot("b", "Bot", backend = "claude", skills = listOf("pdf"), fastModeSupport = "unsupported",
            agentCommands = listOf(AgentCommand("tidy", "Tidy up", skill = true), AgentCommand("compact", "Compact")))
        val mid = SlashCommands.list(bot, "", skills, place = SlashPlace.MidText)
        assertEquals(listOf("pdf", "tidy"), mid.map { it.name })
        assertEquals(listOf(null, "claude"), SlashCommands.groups(mid).map { it.first })
        assertEquals(listOf("tidy"), SlashCommands.list(bot, "ti", skills, place = SlashPlace.MidText).map { it.name })
        val all = SlashCommands.list(bot, "", skills)
        assertEquals(listOf("side", "new", "codync-context", "pdf", "tidy", "compact"), all.map { it.name })
        assertEquals("the agent's skill is a capsule anywhere", listOf(4 until 9), SlashCommands.capsuleWords("fix /tidy now", all, later = true))
        assertEquals("its other commands only leading", emptyList<IntRange>(), SlashCommands.capsuleWords("fix /compact now", all, later = true))
        assertEquals(listOf(0 until 8), SlashCommands.capsuleWords("/compact now", all, later = true))
        assertEquals("starting it, the agent's skill is a capsule that goes as typed, so nothing after it asks", listOf(0 until 5),
            SlashCommands.capsuleWords("/tidy this with /pdf", all, later = true))
        assertEquals("typed in full", listOf(0 until 5), SlashCommands.capsuleWords("/tidy", all, later = false))
        assertEquals("it leads its bubble as a capsule", SentPiece.Words(" this"), SlashCommands.sentPieces("/tidy this", SlashCommands.marks("/tidy this", all, later = true)).last())
        assertFalse("picking it fills it in", all.first { it.name == "tidy" }.newSession)
        val plugin = SlashCommands.list(bot.copy(agentCommands = listOf(AgentCommand("eli5:eli5", "Explain", skill = true))), "", skills)
        assertEquals("a plugin's skill leads as one capsule, name and all", listOf(0 until 10),
            SlashCommands.capsuleWords("/eli5:eli5 this", plugin, later = true))
        assertEquals(SentPiece.Words(" this"), SlashCommands.sentPieces("/eli5:eli5 this", SlashCommands.marks("/eli5:eli5 this", plugin, later = true)).last())
        assertEquals("a group has no agent commands", listOf("pdf"),
            SlashCommands.list(Bot("g", "Team", kind = "group", members = listOf("b"), agentCommands = bot.agentCommands), "", skills, listOf(bot),
                place = SlashPlace.MidText).map { it.name })
    }

    @Test fun `a sent message marks the commands where they act`() {
        val commands = listOf(skill("pdf"), plan)
        assertEquals(listOf(0 until 4, 16 until 20), SlashCommands.capsuleWords("/pdf merge\nthen /pdf and/pdf /pdfx", commands, later = true))
        assertEquals(listOf(4 until 8), SlashCommands.capsuleWords("use /pdf now", commands, later = true))
        assertEquals("an unknown command leading it goes as typed", emptyList<IntRange>(), SlashCommands.capsuleWords("/compact keep /pdf", commands, later = true))
        assertEquals("the host's words: only a leading one", listOf(0 until 4), SlashCommands.capsuleWords("/pdf with /pdf", commands, later = false))
        assertEquals("a built-in leading it: a capsule, and no skill after it", listOf(0 until 5),
            SlashCommands.capsuleWords("/plan the /pdf work", commands, later = true))
        assertEquals("a command later in the text stays text", emptyList<IntRange>(), SlashCommands.capsuleWords("now /plan it", commands, later = true))
    }
}
