package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NewThreadChoiceTest {
    @Test fun `a new thread opens as the last one was, while that can start`() {
        val bots = listOf(BotOn("laptop", "scout"), BotOn("mini", "pacer"))
        fun first(last: NewThreadChoice?, plains: List<String> = listOf("laptop", "mini"), lead: BotOn? = null, of: List<BotOn> = bots) =
            NewThreadChoice.first(last, of, lead, plains)
        val pacer = NewThreadChoice("mini", "pacer", cwd = "/p/pace", place = ThreadPlace.Worktree)
        assertEquals(pacer, first(pacer))
        val onMini = NewThreadChoice("mini", cwd = "/p/notes")
        assertEquals(onMini, first(onMini))
        assertEquals("its bot is gone: no bot on the first that can", NewThreadChoice("laptop"), first(NewThreadChoice("laptop", "pacer")))
        assertEquals("its computer can't", NewThreadChoice("laptop"), first(onMini, plains = listOf("laptop")))
        assertEquals("where every computer needs a bot, the lead", NewThreadChoice("mini", "pacer"), first(null, plains = emptyList(), lead = bots[1]))
        assertEquals("else the first", NewThreadChoice("laptop", "scout"), first(null, plains = emptyList()))
        assertNull(first(pacer, plains = emptyList(), of = emptyList()))
    }

    @Test fun `a thread names its place only where its project is a repository`() {
        val bot = bot(""""cwd":"/h/b1","projects":["/p/app","/p/notes"],"projectGitRepos":[true,false],"worktreeMode":"always"""")
        val plain = NewThreadChoice("laptop", "b1")
        assertTrue(bot.offersPlace(plain))
        assertEquals("its default project, as the bot's mode has it", ThreadPlace.Worktree, bot.place(plain))
        assertNull("nothing picked, nothing sent", bot.setup(plain, takesPlace = true))
        val here = plain.copy(place = ThreadPlace.Here)
        assertEquals(ThreadSetup(place = ThreadPlace.Here), bot.setup(here, takesPlace = true))
        assertNull("an older computer isn't sent one", bot.setup(here, takesPlace = false))
        val notes = here.copy(cwd = "/p/notes")
        assertFalse(bot.offersPlace(notes))
        assertEquals(ThreadSetup(cwd = "/p/notes"), bot.setup(notes, takesPlace = true))
        val away = plain.copy(remote = RemoteFolder("vps", "/srv/app"))
        assertTrue(bot.offersPlace(away))
        assertEquals("in the folder itself there unless a worktree is picked", ThreadPlace.Here, bot.place(away))
        assertEquals(ThreadPlace.Worktree, bot.setup(away.copy(place = ThreadPlace.Worktree), takesPlace = true)?.place)
    }

    @Test fun `without a bot it runs on what was picked, else as the last one there`() {
        val claude = ThreadPick(Login("claude"), ThreadSetup.Model())
        val gpt = ThreadPick(Login("codex", "work"), ThreadSetup.Model("gpt-5", mapOf("effort" to "high")))
        val plan = ThreadSetup.Approval("plan")
        val open = NewThreadChoice("laptop", cwd = "/p/notes")
        val last = ThreadSetup(backend = "codex", loginProfile = "work", model = gpt.model, approval = plan)
        assertEquals(claude, open.plainPick(null, claude))
        assertNull(open.plainApproval(null))
        assertEquals(gpt, open.plainPick(last, claude))
        assertEquals(plan, open.plainApproval(last))
        val picked = open.copy(model = claude)
        assertEquals(claude, picked.plainPick(last, gpt))
        assertNull("the last one's mode was its agent's", picked.plainApproval(last))
        assertEquals("the computer keeps it, for its other devices too", open, picked.copy(approval = plan).forNext)
        val withBot = NewThreadChoice("laptop", "b1", model = gpt)
        assertEquals(withBot, withBot.forNext)
    }

    @Test fun `side by side names no place until one is picked`() {
        val choice = NewThreadChoice("laptop", "b1")
        assertNull(bot(""""projects":["/p/app"],"projectGitRepos":[true],"worktreeMode":"sideBySide"""").place(choice))
        assertEquals(ThreadPlace.Here, bot(""""projects":["/p/app"],"projectGitRepos":[true],"worktreeMode":"off"""").place(choice))
    }

    @Test fun `the picked model stays while the bot's threads start on its agent`() {
        val opus = ThreadSetup.Model("opus")
        val sonnet = ThreadSetup.Model("sonnet")
        val bot = bot(""""backend":"claude","model":"opus"""")
        val choice = NewThreadChoice("laptop", "b1")
        assertEquals(opus, bot.pick(choice).model)
        val picked = choice.copy(model = ThreadPick(Login("claude"), sonnet))
        assertEquals(sonnet, bot.pick(picked).model)
        assertEquals(ThreadSetup(model = sonnet), bot.setup(picked, takesPlace = true))
        assertNull("the bot's own model isn't sent", bot.setup(choice.copy(model = ThreadPick(Login("claude"), opus)), takesPlace = true))
        assertEquals("picked for an agent its threads no longer start on", opus,
            bot.pick(choice.copy(model = ThreadPick(Login("codex"), ThreadSetup.Model("gpt-5")))).model)
    }

    @Test fun `the bot's own model picked keeps none, so the next thread follows the bot`() {
        val onOpus = bot(""""backend":"claude","model":"opus"""")
        val choice = NewThreadChoice("laptop", "b1", cwd = "/p/app")
        val other = onOpus.choosing(ThreadSetup.Model("sonnet"), choice)
        assertEquals(ThreadPick(Login("claude"), ThreadSetup.Model("sonnet")), onOpus.pick(other))
        val back = onOpus.choosing(ThreadSetup.Model("opus"), other)
        assertEquals(choice, back)
        val onHaiku = bot(""""backend":"claude","model":"haiku"""")
        assertEquals("haiku", onHaiku.pick(back).model.id)
        assertEquals(ThreadSetup(cwd = "/p/app"), onHaiku.setup(back, takesPlace = true))
    }

    private fun bot(fields: String) = HostClient.decode(Json.parseToJsonElement("""{"id":"b1","name":"Scout","rev":1,$fields}""").jsonObject)
}
