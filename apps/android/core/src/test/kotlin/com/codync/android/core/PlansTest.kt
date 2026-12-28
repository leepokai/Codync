package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PlansTest {
    private fun bot(fields: String = "") = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1$fields}""").jsonObject)
    private fun work(json: String) = bot(""","work":$json""").work
    private fun entry(kind: String, data: String) = Entry("e", 1, "b", 1, kind, data = Json.parseToJsonElement(data).jsonObject)

    @Test fun `a plan's row decodes, and survives the mirror's copy`() {
        val owner = bot(""","work":[
            {"id":"p","title":"Auth","status":"needsYou","thread":"t","kind":"plan","planDoc":{"version":3,"title":"Auth plan","savedAt":9},
             "started":["w1","w2"],"startCard":true,"origin":"user","seat":false},
            {"id":"w1","title":"Part one","status":"working","fromPlan":{"task":"p","version":3}}]""")
        val (plan, working) = owner.work
        assertEquals(TaskKind.Plan, plan.kind)
        assertEquals(PlanDoc(3, "Auth plan", 9), plan.planDoc)
        assertEquals(listOf("w1", "w2"), plan.started)
        assertTrue(plan.startCard)
        assertEquals(TaskKind.Work, working.kind)
        assertEquals(FromPlan("p", 3), working.fromPlan)
        assertEquals(owner, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), owner)).jsonObject))
    }

    @Test fun `plan fields this app can't read are none, never a lost row`() {
        val (task) = work("""[{"id":"p","status":"working","kind":"sketch","planDoc":{"title":"x"},"started":"w1","fromPlan":{"version":2},"startCard":"yes"}]""")
        assertEquals(WorkTask("p", status = WorkStatus.Working), task)
        assertEquals("an older host's row is work", TaskKind.Work, work("""[{"id":"w","status":"done"}]""").single().kind)
    }

    @Test fun `a plan says the OS sandbox holds it only where its host does`() {
        fun plan(field: String) = work("""[{"id":"p","title":"Auth","status":"working","kind":"plan"$field}]""").single()
        val held = plan(""","hold":"sandbox"""")
        assertTrue(held.planHoldExplanation.orEmpty().startsWith("The OS sandbox keeps it from changing your files"))
        // Hosts before 2.64.0 also held plans by the agent's mode, Codync's checks or a copy, or named no hold.
        for (hold in listOf("\"mode\"", "\"gate\"", "\"copy\"", "\"vault\"", "\"\"", "7", "null")) {
            val task = plan(""","hold":$hold,"sandboxReason":"bubblewrap isn't installed"""")
            assertEquals("Auth" to TaskKind.Plan, task.title to task.kind)
            assertNull(hold, task.planHoldExplanation)
        }
        assertNull(plan("").planHoldExplanation)
    }

    @Test fun `a bot says why its chat opens no plan thread`() {
        val held = bot(""","planUnavailable":{"reason":"agent","text":"Plan mode isn't available here: Hermes runs its tools in its gateway."}""")
        assertEquals(PlanUnavailable("agent", "Plan mode isn't available here: Hermes runs its tools in its gateway."), held.planUnavailable)
        assertNull(bot(""","planUnavailable":null""").planUnavailable)
        assertNull("an older host says nothing: plans open", bot().planUnavailable)
        // A reason a newer host adds still holds the plan back; one with no text to show reads as none, never a lost bot.
        assertEquals("moon", bot(""","planUnavailable":{"reason":"moon","text":"No."}""").planUnavailable?.reason)
        val odd = bot(""","planUnavailable":{"reason":"agent"}""")
        assertEquals("Bot" to null, odd.name to odd.planUnavailable)
        assertEquals(held, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), held)).jsonObject))
    }

    @Test fun `readPlan's answer lists every version, newest first`() {
        val plan = PlanText.decode(Json.parseToJsonElement("""{"version":2,"title":"Auth","text":"# Auth\n- one","savedAt":5,
            "versions":[{"version":2,"title":"Auth","savedAt":5},{"version":1,"title":"Draft","savedAt":1},{"title":"no version"}]}"""))
        assertEquals(PlanText(2, "Auth", "# Auth\n- one", 5, listOf(PlanDoc(2, "Auth", 5), PlanDoc(1, "Draft", 1))), plan)
        assertNull(PlanText.decode(Json.parseToJsonElement("""{"text":"no version"}""")))
        assertTrue(isNoPlanYet("no plan saved yet"))
        assertFalse(isNoPlanYet("no such plan"))
    }

    @Test fun `a plan's entries open the plan thread, a version, or fold the chat`() {
        assertEquals(PlanLink("p", "Auth"), entry("notice", """{"text":"Planning · Auth","planThread":{"id":"p","title":"Auth"}}""").planLink)
        assertNull(entry("notice", """{"text":"Planning · Auth","planThread":{"title":"Auth"}}""").planLink)
        assertEquals(PlanDoc(3, "Auth"), entry("notice", """{"text":"Plan saved · v3 · Auth","planDoc":{"version":3,"title":"Auth"}}""").savedPlan)
        assertNull("a user's message is no save", entry("user", """{"planDoc":{"version":3}}""").savedPlan)
        assertEquals("User: hi\nBot: hello", entry("user", """{"text":"Auth","planContext":"User: hi\nBot: hello"}""").planContext)
        assertNull(entry("user", """{"text":"Auth","planContext":"  "}""").planContext)
    }

    @Test fun `a created bot's line names the bot, an older computer's names none`() {
        assertEquals("b1", entry("notice", """{"text":"Created bot Scout","createdBotId":"b1"}""").createdBotId)
        assertNull(entry("notice", """{"text":"Created bot Scout"}""").createdBotId)
    }

    @Test fun `a plan links to the work it started, a working thread to its plan`() {
        val plan = WorkTask("p", "Auth", WorkStatus.Done, kind = TaskKind.Plan, started = listOf("w2", "gone", "w1"))
        val one = WorkTask("w1", "One", WorkStatus.Working, fromPlan = FromPlan("p", 2))
        val two = WorkTask("w2", "Two", WorkStatus.Waiting, fromPlan = FromPlan("p", 2))
        val work = listOf(plan, one, two)
        assertEquals(listOf("w2", "w1"), planLinks(plan, work).working.map { it.id })
        assertNull(planLinks(plan, work).from)
        assertEquals(plan to 2, planLinks(one, work).from)
        assertTrue(planLinks(WorkTask("x", status = WorkStatus.Done), work).isEmpty)
        assertTrue("a plan no longer held links nowhere", planLinks(one, listOf(one)).isEmpty)
    }

    @Test fun `a plan lists where its group puts it, before the group's other threads`() {
        val owner = bot(""","cwd":"/home/me/app"""").copy(work = listOf(
            WorkTask("work", "Work", WorkStatus.Done, createdAt = 1),
            WorkTask("plan", "Plan", WorkStatus.Working, createdAt = 2, kind = TaskKind.Plan, origin = ThreadOrigin.User),
            WorkTask("card", "Start card", WorkStatus.NeedsYou, createdAt = 3, kind = TaskKind.Plan, origin = ThreadOrigin.User, startCard = true),
            WorkTask("old", "Old plan", WorkStatus.Done, createdAt = 0, kind = TaskKind.Plan, folder = "/home/me/docs"),
        ))
        val sections = { grouping: ThreadGrouping -> threadSections(listOf(owner), { it }, { it.id }, { "Mac" }, grouping) }
        for (grouping in ThreadGrouping.entries) {
            assertEquals(grouping.name, listOf("card"), sections(grouping).needsYou.map { it.task.id })
            val listed = sections(grouping).let { all -> all.recent + all.groups.flatMap { it.rows } + all.byStatus.flatMap { it.second } }
            assertEquals(grouping.name, setOf("work", "plan", "old"), listed.map { it.task.id }.toSet())
        }
        for (grouping in listOf(ThreadGrouping.Bot, ThreadGrouping.Computer)) {
            val group = sections(grouping).groups.single()
            assertEquals(grouping.name, listOf("work"), group.threads.map { it.task.id })
            assertEquals(grouping.name, listOf("plan", "old"), group.plans.map { it.task.id })
            assertEquals(grouping.name, listOf("plan", "old", "work"), group.rows.map { it.task.id })
        }
        // By folder: a plan in another folder is that folder's plan; one in the bot's own folder is with the rest.
        val byFolder = sections(ThreadGrouping.Folder)
        assertEquals(listOf("old"), byFolder.groups.single().plans.map { it.task.id })
        assertEquals(listOf("plan", "work"), byFolder.recent.map { it.task.id })
    }

    @Test fun `a plan not started yet stays open, in Threads and never in Recent or Done`() {
        val tasks = work("""[
            {"id":"o","title":"Open","status":"done","thread":"t-o","kind":"plan","seat":false,"planOpen":true,"origin":"user"},
            {"id":"r","title":"Record","status":"done","thread":"t-r","kind":"plan","seat":false,"started":["w"],"origin":"user"}]""")
        assertEquals(listOf(true, false), tasks.map { it.planOpen })
        val sections = workSections(tasks, 2)
        assertEquals(listOf("o"), sections.outside.map { it.id })
        assertEquals("a plan work started from is a record", listOf("r"), sections.recent.map { it.id })
        assertEquals(0, sections.inUse)
        val owner = bot().copy(work = tasks)
        val byStatus = threadSections(listOf(owner), { it }, { it.id }, { "Mac" }, ThreadGrouping.Status).byStatus
        assertEquals(listOf(StatusGroup.Waiting to listOf("o"), StatusGroup.Rest to listOf("r")), byStatus.map { (group, rows) -> group to rows.map { it.task.id } })
    }
}
