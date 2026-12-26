package com.codync.android.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WorkTest {
    private fun bot(fields: String = "") = HostClient.decode(Json.parseToJsonElement("""{"id":"b","name":"Bot","rev":1$fields}""").jsonObject)
    private fun work(json: String) = bot(""","work":$json""").work
    private fun task(id: String, status: WorkStatus) = WorkTask(id, status = status)

    @Test fun `a bot's folder name is its default project's, else its own folder's (null) or its project folder's`() {
        assertEquals("app", bot(""","cwd":"/home/b","managedWorkspace":true,"projects":["/p/app","/p/web"]""").folderName)
        assertNull(bot(""","cwd":"/home/b","managedWorkspace":true,"projects":[]""").folderName)
        assertEquals("site", bot(""","cwd":"/p/site/"""").folderName)
    }

    @Test fun `a thread's permissions decode as the host sends them, and as nothing from an older host`() {
        val tasks = work("""[{"id":"a","status":"working","permissions":{"mode":"agent-full-access"}},
            {"id":"b","status":"working","permissions":{"mode":null,"own":true}},{"id":"c","status":"working"}]""")
        assertEquals(ThreadPermissions("agent-full-access"), tasks[0].permissions)
        assertEquals(ThreadPermissions(null, own = true), tasks[1].permissions)
        assertNull(tasks[2].permissions)
    }

    @Test fun `a thread's Fast mode and summarizing decode as the host sends them, and as off and none from an older host`() {
        val tasks = work("""[{"id":"a","status":"working","fastMode":true,"compaction":"early"},
            {"id":"b","status":"working","fastMode":false,"compaction":120000},
            {"id":"c","status":"working","fastMode":"yes","compaction":{"odd":1}},{"id":"d","status":"working"}]""")
        assertEquals(listOf(true, false, false, false), tasks.map { it.fastMode })
        assertEquals(listOf(Compaction.Early, Compaction.Tokens(120_000), Compaction.Off, null), tasks.map { it.compaction })
        val mirrored = HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot(""","work":[]""").copy(work = tasks))).jsonObject)
        assertEquals("they survive the mirror's copy", tasks, mirrored.work)
    }

    @Test fun `a thread's clock counts what runs now, not the hours since its task began`() {
        val task = WorkTask("w1", "Fix login", WorkStatus.Working, startedAt = 5, activeSince = 8)
        assertEquals(8L, task.workingSince)
        assertEquals("an older host says only when the task started", 5L, task.copy(activeSince = null).workingSince)
        assertNull("no clock while it waits to resend", task.copy(activeSince = null, phase = ThreadPhase.Awaiting).workingSince)
    }

    @Test fun `a bot's work decodes, and survives the mirror's copy`() {
        val bot = bot(""","maxThreads":4,"work":[
            {"id":"w1","title":"Fix login","status":"working","activity":"Reading","thread":"thread-1","wait":null,"cutIn":false,"createdAt":3,"startedAt":5,"activeSince":8,"endedAt":null,"result":"","brief":"x"},
            {"id":"w2","title":"Docs","status":"waiting","thread":null,"wait":{"kind":"behind","ahead":2},"cutIn":true,"createdAt":4},
            {"id":"w3","title":"CI","status":"failed","thread":"thread-0","createdAt":1,"startedAt":2,"endedAt":9,"result":"No network"}]""")
        assertEquals(listOf(
            WorkTask("w1", "Fix login", WorkStatus.Working, "Reading", "thread-1", createdAt = 3, startedAt = 5, activeSince = 8),
            WorkTask("w2", "Docs", WorkStatus.Waiting, wait = WorkWait(WaitKind.Behind, 2), cutIn = true, createdAt = 4),
            WorkTask("w3", "CI", WorkStatus.Failed, thread = "thread-0", createdAt = 1, startedAt = 2, endedAt = 9, result = "No network")), bot.work)
        assertEquals(4, bot.maxThreads)
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a task names the agent its thread runs on`() {
        val owner = bot(""","backend":"claude","work":[{"id":"a","status":"working","runsOn":"codex"},{"id":"b","status":"waiting"},{"id":"c","status":"working","agent":"gemini"}]""")
        assertEquals(listOf("codex", "claude", "gemini"), owner.work.map { it.agentOf(owner) })
        assertNull("the box of threads without a bot has no agent of its own", owner.work[1].agentOf(owner.copy(plain = true)))
    }

    @Test fun `a thread an outside app started names that app`() {
        val work = work("""[{"id":"a","status":"working","startedBy":{"label":"Cursor","client":"c1","level":"ask"}},{"id":"b","status":"working"}]""")
        assertEquals(listOf("Cursor", null), work.map { it.startedBy?.label })
    }

    @Test fun `a task started from a group names it, and a group that doesn't read never loses the task`() {
        val work = work("""[{"id":"a","status":"working","group":{"id":"g","name":"Crew"}},{"id":"b","status":"working","group":"Crew"},
            {"id":"c","status":"working","group":{"id":"g","name":""}},{"id":"d","status":"working"}]""")
        assertEquals(listOf("a", "b", "c", "d"), work.map { it.id })
        assertEquals(listOf(FromGroup("g", "Crew"), null, null, null), work.map { it.group })
    }

    @Test fun `a member's line about its task in a group reads, and one that doesn't is its text`() {
        fun entry(data: String) = Entry("e", 1, "g", 1, "agent", data = Json.parseToJsonElement(data).jsonObject)
        assertEquals(GroupTask("m1", "t1", "Fix login", GroupTaskStatus.Done, "Patched auth.rs"),
            entry("""{"text":"Finished: Fix login","groupTask":{"bot":"m1","task":"t1","title":"Fix login","status":"done","summary":"Patched auth.rs"}}""").groupTask)
        assertEquals(GroupTaskStatus.Started, entry("""{"groupTask":{"bot":"m1","task":"t1","title":"x","status":"started"}}""").groupTask?.status)
        assertNull("a status this app doesn't know", entry("""{"groupTask":{"bot":"m1","task":"t1","status":"paused"}}""").groupTask)
        assertNull("no bot", entry("""{"groupTask":{"task":"t1","status":"done"}}""").groupTask)
        assertNull(entry("""{"groupTask":"nope"}""").groupTask)
        assertNull(entry("""{"text":"Hi"}""").groupTask)
    }

    @Test fun `a host from before the box has no work and no ceiling`() {
        assertEquals(emptyList<WorkTask>(), bot().work)
        assertNull(bot().maxThreads)
        assertNull(BotDraft.from(bot()).maxThreads)
        assertFalse("maxThreads" in BotDraft.from(bot()).body(null))
    }

    @Test fun `work this app can't read never loses the bot`() {
        assertEquals(emptyList<WorkTask>(), work("null"))
        assertEquals(emptyList<WorkTask>(), work(""""soon""""))
        assertEquals(emptyList<WorkTask>(), work("""{"id":"w1","status":"working"}"""))
        // A task without an id or in a status this app doesn't know is left out; one with fields missing or null still shows.
        val mixed = work("""[7, {"title":"No id","status":"working"}, {"id":"w1","status":"paused"}, {"id":"w2"},
            {"id":"w3","status":"done","title":null,"startedAt":null}, {"id":"w4","status":"waiting"}]""")
        assertEquals(listOf(task("w3", WorkStatus.Done), task("w4", WorkStatus.Waiting)), mixed)
    }

    @Test fun `a reason to wait this app can't read is none`() {
        fun wait(json: String) = work("""[{"id":"w1","status":"waiting","wait":$json}]""").single().wait
        assertEquals(WorkWait(WaitKind.Next), wait("""{"kind":"next"}"""))
        assertEquals(WorkWait(WaitKind.Behind, 1), wait("""{"kind":"behind"}"""))
        assertEquals(WorkWait(WaitKind.Usage), wait("""{"kind":"usage","ahead":null}"""))
        // The agent near its limit, by name; an older host's names none.
        assertEquals(WorkWait(WaitKind.Usage, agent = "Claude Code"), wait("""{"kind":"usage","agent":"Claude Code"}"""))
        // Every agent of its chain rests: it goes on when the first resets.
        assertEquals(WorkWait(WaitKind.LimitReset, at = 9000), wait("""{"kind":"limitReset","at":9000}"""))
        for (malformed in listOf("\"next\"", """{"kind":"soon"}""", "{}", "7", """{"kind":"behind","ahead":"two"}""")) assertNull(malformed, wait(malformed))
    }

    @Test fun `a thread says the fallback it runs on and whether it runs on a pick of its own`() {
        val row = work("""[{"id":"w1","status":"working","runsOn":"codex","loginProfile":"c1","pinned":true,
            "fallback":{"step":1,"agent":"codex","loginProfile":"c1","model":"gpt-5.5","head":{"agent":"claude","loginProfile":null},
            "headRest":{"until":9000,"reason":"usageLimit"},"headBack":false}}]""").single()
        assertTrue(row.pinned)
        val fallback = row.fallback!!
        assertEquals(Login("codex", "c1"), fallback.login)
        assertEquals(Login("claude"), fallback.head.login)
        assertEquals(HeadRest(9000, "usageLimit"), fallback.rest)
        assertFalse(fallback.headBack)
        val back = work("""[{"id":"w1","status":"working","fallback":{"step":2,"agent":"gemini","head":{"agent":"claude"},"headRest":null,"headBack":true}}]""")
            .single().fallback
        assertTrue(back!!.headBack); assertNull(back.rest)
        // An older host's row, or a fallback this app can't read: on its own agent, no pick of its own; the row stays.
        val old = work("""[{"id":"w1","status":"working"},{"id":"w2","status":"working","fallback":"codex","pinned":null}]""")
        assertEquals(listOf(null, null), old.map { it.fallback })
        assertEquals(listOf(false, false), old.map { it.pinned })
    }

    @Test fun `the ceiling stays within one to 99, and one this app can't read is none`() {
        assertEquals(1, bot(""","maxThreads":0""").maxThreads)
        assertEquals(9, bot(""","maxThreads":9""").maxThreads)
        assertEquals(MAX_THREADS, bot(""","maxThreads":500""").maxThreads)
        assertEquals(3, bot(""","maxThreads":3.0""").maxThreads)
        for (malformed in listOf("\"3\"", "true", "[3]", "{}")) assertNull(malformed, bot(""","maxThreads":$malformed""").maxThreads)
    }

    @Test fun `null is no ceiling, never a host without the box, and goes back as null`() {
        val unlimited = bot(""","maxThreads":null""")
        assertEquals(UNLIMITED_THREADS, unlimited.maxThreads)
        assertNull("no field: a host before the box", bot().maxThreads)
        assertEquals(JsonNull, BotDraft.from(unlimited).body(null)["maxThreads"])
        assertEquals(UNLIMITED_THREADS, BotDraft.from(unlimited).rebased(BotDraft.from(unlimited), BotDraft.from(unlimited)).maxThreads)
        val busy = listOf("a", "b", "c", "d").map { task(it, WorkStatus.Working) } + task("w", WorkStatus.Waiting)
        val sections = workSections(busy, UNLIMITED_THREADS)
        assertEquals(listOf<Int?>(null, 0), listOf(sections.atOnce, sections.free))
        assertFalse("never full", canCutIn(busy, UNLIMITED_THREADS))
    }

    @Test fun `the ceiling is saved with the bot's other settings`() {
        val draft = BotDraft.from(bot(""","maxThreads":3""")).copy(maxThreads = 5)
        assertEquals("5", draft.body(null).getValue("maxThreads").toString())
    }

    @Test fun `tasks fall into threads, the box and recent, in the order their rows show`() {
        val work = listOf(task("a", WorkStatus.Working), task("b", WorkStatus.NeedsYou), task("c", WorkStatus.Working), task("d", WorkStatus.Waiting),
            task("e", WorkStatus.Waiting), task("f", WorkStatus.Stopped), task("g", WorkStatus.Done), task("h", WorkStatus.Failed))
        val sections = workSections(work, 4)
        assertEquals(listOf("b", "a", "c"), sections.threads.map { it.id })
        assertEquals(listOf("d", "e"), sections.box.map { it.id })
        assertEquals(listOf("f", "g", "h"), sections.recent.map { it.id })
        // Three run of four: one place is free.
        assertEquals(1 to 4, sections.free to sections.atOnce)
        // More running than the ceiling (it was just lowered): none free, and the heading says what is true, `3 / 2`.
        assertEquals(0 to 2, workSections(work, 2).let { it.free to it.atOnce })
        // A host that sends no ceiling counts as three.
        assertEquals(WorkSections(emptyList(), emptyList(), 0, 3, emptyList(), emptyList()), workSections(emptyList(), null))
        assertEquals(0 to 3, workSections(work, null).let { it.free to it.atOnce })
    }

    @Test fun `the seats in use are what the host says`() {
        // A thread waiting on the user keeps its seat: both take one, none is free, and the first in line may cut in.
        val now = work("""[{"id":"a","status":"working","seat":true},{"id":"b","status":"needsYou","seat":true},{"id":"c","status":"waiting","seat":false}]""")
        val full = workSections(now, 2)
        assertEquals(Triple(2, 2, 0), Triple(full.threads.size, full.inUse, full.free))
        assertTrue(canCutIn(now, 2))
        // An older host that lent the asking thread's seat says so, and is believed.
        val work = work("""[{"id":"a","status":"working","seat":true},{"id":"b","status":"needsYou","seat":false},{"id":"c","status":"waiting","seat":false}]""")
        val sections = workSections(work, 2)
        assertEquals(Triple(1, 1, 1), Triple(sections.threads.size, sections.inUse, sections.free))
        assertEquals(listOf("b"), sections.outside.map { it.id })
        // A seat is free: nothing has to give way.
        assertFalse(canCutIn(work, 2))
        // An older host says nothing: every live task takes one.
        val old = listOf(task("a", WorkStatus.Working), task("b", WorkStatus.NeedsYou), task("c", WorkStatus.Waiting))
        assertEquals(2, workSections(old, 2).inUse)
        assertTrue(canCutIn(old, 2))
    }

    @Test fun `threads in a seat and outside the limit split, each needs-you first`() {
        val work = work("""[{"id":"a","status":"working","seat":true},{"id":"b","status":"working","seat":false},{"id":"c","status":"needsYou","seat":false},
            {"id":"d","status":"needsYou","seat":true},{"id":"e","status":"waiting","seat":false},{"id":"f","status":"done","seat":false}]""")
        val sections = workSections(work, 3)
        assertEquals(listOf("d", "a"), sections.threads.map { it.id })
        assertEquals(listOf("c", "b"), sections.outside.map { it.id })
        assertEquals(2 to 1, sections.inUse to sections.free)
        // An older host says nothing: every live task takes a seat, none is outside.
        assertTrue(workSections(listOf(task("a", WorkStatus.Working), task("b", WorkStatus.NeedsYou)), 3).outside.isEmpty())
    }

    @Test fun `Threads show with work or a group chat, and a row to show`() {
        val mine = work("""[{"id":"u","status":"working","seat":false}]""")
        val waiting = listOf(task("w", WorkStatus.Waiting))
        assertFalse("an idle bot has no Threads", workSections(emptyList(), 3).showsThreads(replying = false))
        assertTrue("a group chat alone shows them", workSections(emptyList(), 3).showsThreads(replying = true))
        assertTrue(workSections(emptyList(), UNLIMITED_THREADS).showsThreads(replying = true))
        assertTrue("a thread outside the limit alone", workSections(mine, UNLIMITED_THREADS).showsThreads(replying = false))
        assertFalse("no row to show", workSections(waiting, UNLIMITED_THREADS).showsThreads(replying = false))
        assertTrue("its free seats", workSections(waiting, 2).showsThreads(replying = false))
    }

    @Test fun `a bot's group chats decode, leniently, and none from an older host`() {
        val bot = bot(""","groupChats":[{"group":"g1","status":"working","activity":"Reading","startedAt":5},
            {"group":"g2","status":"needsYou","activity":""},{"group":"","status":"working"},{"group":"g3","status":"done"},{"status":"working"},"x",null]""")
        assertEquals(listOf(GroupChat("g1", WorkStatus.Working, "Reading", 5), GroupChat("g2", WorkStatus.NeedsYou)), bot.groupChats)
        assertTrue(bot().groupChats.isEmpty())
        for (malformed in listOf("null", "{}", "\"x\"")) assertTrue(malformed, bot(""","groupChats":$malformed""").groupChats.isEmpty())
    }

    @Test fun `only the tasks a thread has are live`() {
        assertEquals(listOf(WorkStatus.Working, WorkStatus.NeedsYou), WorkStatus.entries.filter { it.live })
        assertEquals(listOf(WorkStatus.Done, WorkStatus.Failed, WorkStatus.Stopped), WorkStatus.entries.filter { it.ended })
    }

    @Test fun `cutting in is for when every place is taken`() {
        val two = listOf(task("a", WorkStatus.Working), task("b", WorkStatus.NeedsYou), task("c", WorkStatus.Waiting), task("d", WorkStatus.Done))
        assertTrue(canCutIn(two, 2))
        assertFalse(canCutIn(two, 3))
        // A host that sends no ceiling counts as three.
        assertFalse(canCutIn(two, null))
        assertTrue(canCutIn(two + task("e", WorkStatus.Working), null))
        // A freed place wouldn't start one that follows unfinished work or waits for usage.
        for (kind in listOf(WaitKind.After, WaitKind.Usage, WaitKind.LimitReset)) {
            val held = task("c", WorkStatus.Waiting).copy(wait = WorkWait(kind))
            assertFalse(canCutIn(listOf(task("a", WorkStatus.Working), held), 1))
        }
    }

    @Test fun `a row offers what its task can take, the action that shows first`() {
        val work = listOf(task("a", WorkStatus.Working), task("b", WorkStatus.NeedsYou), task("c", WorkStatus.Waiting), task("d", WorkStatus.Waiting),
            task("e", WorkStatus.Done), task("f", WorkStatus.Failed), task("g", WorkStatus.Stopped))
        fun actions(id: String, maxThreads: Int? = 3) = workActions(work.first { it.id == id }, work, maxThreads)
        assertEquals(listOf(WorkAction.Stop), actions("a"))
        assertEquals(listOf(WorkAction.Stop), actions("b"))
        // The first in line can only be dropped, until every place is taken: then it can cut in.
        assertEquals(listOf(WorkAction.Drop), actions("c"))
        assertEquals(listOf(WorkAction.CutIn, WorkAction.Drop), actions("c", maxThreads = 2))
        assertEquals(listOf(WorkAction.First, WorkAction.Drop), actions("d", maxThreads = 2))
        assertEquals(listOf(WorkAction.Drop), actions("e"))
        assertEquals(listOf(WorkAction.Retry, WorkAction.Drop), actions("f"))
        assertEquals(listOf(WorkAction.Retry, WorkAction.Drop), actions("g"))
        assertEquals(listOf(WorkAction.Stop, WorkAction.Drop), WorkAction.entries.filter { it.destructive })
    }

    @Test fun `a task waiting for usage starts anyway or opens the setting, first in line or not`() {
        val first = task("u", WorkStatus.Waiting).copy(wait = WorkWait(WaitKind.Usage, agent = "Claude Code"))
        val behind = task("v", WorkStatus.Waiting).copy(wait = WorkWait(WaitKind.Usage))
        val work = listOf(task("a", WorkStatus.Working), first, behind)
        for (maxThreads in listOf(1, 3, UNLIMITED_THREADS)) {
            assertEquals(listOf(WorkAction.StartAnyway, WorkAction.Settings, WorkAction.Drop), workActions(first, work, maxThreads, true))
            // Behind another, it may still go first.
            assertEquals(listOf(WorkAction.StartAnyway, WorkAction.Settings, WorkAction.First, WorkAction.Drop), workActions(behind, work, maxThreads, false))
            // An older host has neither (its cut-in would close a thread): the row offers what any waiting one does.
            assertEquals(listOf(WorkAction.Drop), workActions(first, work, maxThreads))
            assertEquals(listOf(WorkAction.First, WorkAction.Drop), workActions(behind, work, maxThreads))
        }
        assertEquals("play.fill", WorkAction.StartAnyway.symbol)
        assertEquals("gearshape", WorkAction.Settings.symbol)
    }

    @Test fun `slowing down near the usage limit is the bot's setting, never sent to a host without it`() {
        assertNull(bot().slowNearLimit)
        assertNull(BotDraft.from(bot()).slowNearLimit)
        assertFalse("slowNearLimit" in BotDraft.from(bot()).body(null))
        val slow = bot(""","slowNearLimit":true""")
        assertEquals(true, slow.slowNearLimit)
        assertEquals("false", BotDraft.from(slow).copy(slowNearLimit = false).body(null).getValue("slowNearLimit").toString())
        val base = BotDraft.from(slow)
        assertEquals(false, base.rebased(base, BotDraft.from(bot(""","slowNearLimit":false"""))).slowNearLimit)
    }

    @Test fun `a bot's usage brakes and their percents are saved only to a host that has them`() {
        val old = BotDraft.from(bot())
        assertFalse(listOf("pauseNearLimit", "pauseNearLimitPercent", "slowNearLimitPercent").any { it in old.body(null) })
        val brakes = bot(""","slowNearLimit":false,"slowNearLimitPercent":75,"pauseNearLimit":false,"pauseNearLimitPercent":90""")
        assertEquals(listOf<Any?>(false, 90, 75), listOf(brakes.pauseNearLimit, brakes.pauseNearLimitPercent, brakes.slowNearLimitPercent))
        val body = BotDraft.from(brakes).copy(pauseNearLimit = true, pauseNearLimitPercent = 80).body(null)
        assertEquals(listOf("true", "80"), listOf(body.getValue("pauseNearLimit").toString(), body.getValue("pauseNearLimitPercent").toString()))
    }

    @Test fun `the threads list puts what needs you first, groups folders and routines, and keeps the rest newest first`() {
        val home = bot(""","cwd":"/home/me/app"""").copy(work = listOf(
            WorkTask("old", "Old", WorkStatus.Done, createdAt = 1),
            WorkTask("asks", "Asks", WorkStatus.NeedsYou, createdAt = 2),
            WorkTask("own", "Own folder", WorkStatus.Working, createdAt = 3, folder = "/home/me/app"),
            WorkTask("docs", "Docs", WorkStatus.Done, createdAt = 4, folder = "/home/me/docs"),
            WorkTask("run1", "Nightly", WorkStatus.Done, createdAt = 5, source = WorkSource(SourceKind.Routine, "r")),
            WorkTask("run2", "Nightly", WorkStatus.Failed, createdAt = 6, source = WorkSource(SourceKind.Routine, "r")),
            WorkTask("new", "New", WorkStatus.Waiting, createdAt = 7),
        ))
        val folders = threadSections(listOf(home), { it }, { it.id }, { "Mac" }, ThreadGrouping.Folder)
        assertEquals(listOf("asks"), folders.needsYou.map { it.task.id })
        assertEquals(listOf("routine:b:r" to listOf("run2", "run1"), "folder:/home/me/docs" to listOf("docs")),
            folders.groups.map { group -> group.key to group.rows.map { it.task.id } })
        assertEquals("docs", folders.groups[1].title)
        assertEquals(listOf("new", "own", "old"), folders.recent.map { it.task.id })
        // No grouping lists everything under Recent, newest first.
        val flat = threadSections(listOf(home), { it }, { it.id }, { "Mac" }, ThreadGrouping.None)
        assertTrue(flat.groups.isEmpty())
        assertEquals(listOf("new", "run2", "run1", "docs", "own", "old"), flat.recent.map { it.task.id })
        // By last active: one added earlier but ended later comes first (iOS's same case).
        val moved = bot(""","cwd":"/c"""").copy(work = listOf(WorkTask("late", "late", WorkStatus.Done, createdAt = 5),
            WorkTask("early", "early", WorkStatus.Done, createdAt = 1, endedAt = 9)))
        assertEquals(listOf("early", "late"), threadSections(listOf(moved), { it }, { it.id }, { "Mac" }, ThreadGrouping.None, byActivity = true).recent.map { it.task.id })
        // An empty folder names no place.
        assertEquals(null, WorkTask("x", "x", WorkStatus.Done, folder = "").wherePath)
        // Every thread in a folder Codync made for it, in one "Own folder" group, not one per folder.
        val box = bot(""","cwd":"/home/me","plain":true""").copy(work = listOf(
            WorkTask("x", "x", WorkStatus.Done, createdAt = 1, folder = "/home/me/.codync/threads/1", ownFolder = true),
            WorkTask("y", "y", WorkStatus.Done, createdAt = 2, folder = "/home/me/.codync/threads/2", ownFolder = true)))
        val alone = threadSections(listOf(box), { it }, { it.id }, { "Mac" }, ThreadGrouping.Folder).groups
        assertEquals(listOf(Triple(OWN_FOLDER_GROUP, "Own folder", listOf("y", "x"))), alone.map { Triple(it.key, it.title, it.rows.map { r -> r.task.id }) })
        // By bot, every computer's threads without a bot in one "No bot" group, newest first, where the first box comes.
        val boxes = listOf("mac/box" to box, "mini/box" to box.copy(work = listOf(WorkTask("z", "z", WorkStatus.Working, createdAt = 3))))
        val byBot = threadSections(listOf("mac/a" to home) + boxes, { it.second }, { it.first }, { "Mac" }, ThreadGrouping.Bot).groups
        assertEquals(listOf("bot:mac/a" to home.name, NO_BOT_GROUP to "No bot"), byBot.map { it.key to it.title })
        assertEquals(listOf("z", "y", "x"), byBot[1].rows.map { it.task.id })
    }

    @Test fun `the threads search finds threads by title or bot name, newest first, and never a plain box by its name`() {
        val fixer = bot().copy(name = "Fixer", work = listOf(WorkTask("old", "Login bug", WorkStatus.Done, thread = "t1", createdAt = 1),
            WorkTask("new", "Docs", WorkStatus.Working, thread = "t2", createdAt = 3), WorkTask("queued", "Login page", WorkStatus.Waiting, createdAt = 4)))
        val plain = bot(""","plain":true""").copy(name = "Fixer box", work = listOf(WorkTask("loose", "Notes", WorkStatus.Done, thread = "t3", createdAt = 2)))
        val roster = listOf(fixer, plain)
        assertEquals(listOf("new", "loose", "old"), threadMatches(roster, { it }, " ").map { it.task.id })
        assertEquals(listOf("old"), threadMatches(roster, { it }, "login").map { it.task.id })
        assertEquals(listOf("new", "old"), threadMatches(roster, { it }, "FIXER").map { it.task.id })
    }

    @Test fun `a task says where it came from, and a source this app doesn't know reads as the bot's own`() {
        val sources = work("""[{"id":"a","status":"working"}, {"id":"b","status":"working","source":{"kind":"routine","id":"r1"}},
            {"id":"c","status":"working","source":{"kind":"request","id":"bot-2"}}, {"id":"d","status":"working","source":{"kind":"request"}},
            {"id":"e","status":"working","source":{"kind":"webhook","id":"x"}}, {"id":"f","status":"working","source":"routine"},
            {"id":"g","status":"working","source":{"kind":"request","id":null}}]""").map { it.source }
        assertEquals(listOf(null, WorkSource(SourceKind.Routine, "r1"), WorkSource(SourceKind.Request, "bot-2"), WorkSource(SourceKind.Request), null, null,
            WorkSource(SourceKind.Request)), sources)
    }

    @Test fun `a routine's run or another bot's request is retried and set aside by its own rules`() {
        val routine = WorkSource(SourceKind.Routine, "r1")
        val request = WorkSource(SourceKind.Request, "bot-2")
        assertTrue(canRetry(task("a", WorkStatus.Failed)))
        assertTrue(canRetry(task("a", WorkStatus.Stopped)))
        // It runs the routine again.
        assertTrue(canRetry(task("a", WorkStatus.Stopped).copy(source = routine)))
        assertFalse(canRetry(task("a", WorkStatus.Failed).copy(source = request)))
        assertFalse(canRetry(task("a", WorkStatus.Stopped).copy(source = WorkSource(SourceKind.Request))))
        for (status in listOf(WorkStatus.Waiting, WorkStatus.Working, WorkStatus.NeedsYou, WorkStatus.Done)) assertFalse(status.name, canRetry(task("a", status)))
        assertEquals(listOf(WorkAction.Drop), workActions(task("a", WorkStatus.Failed).copy(source = request), emptyList(), 3))

        assertTrue(givesWay(task("a", WorkStatus.Working)))
        assertTrue(givesWay(task("a", WorkStatus.NeedsYou)))
        assertFalse(givesWay(task("a", WorkStatus.Waiting)))
        assertFalse(givesWay(task("a", WorkStatus.Working).copy(source = routine)))
        assertFalse(givesWay(task("a", WorkStatus.NeedsYou).copy(source = request)))

        val waiting = task("w", WorkStatus.Waiting)
        assertFalse(canCutIn(listOf(task("a", WorkStatus.Working).copy(source = routine), task("b", WorkStatus.Working).copy(source = request), waiting), 2))
        assertTrue(canCutIn(listOf(task("a", WorkStatus.Working).copy(source = routine), task("b", WorkStatus.Working), waiting), 2))
        // A routine task may cut in itself.
        assertTrue(canCutIn(listOf(task("a", WorkStatus.Working), waiting.copy(source = routine)), 1))
    }

    @Test fun `a host with projects gets the whole list, default first, and the worktree mode, never a cwd`() {
        val bot = bot(""","cwd":"/home/me/.codync/bots/b/workspace","managedWorkspace":true,"threadWorktrees":true,
            "projects":["/p/app","/p/docs"],"projectGitRepos":[true,false],"worktreeMode":"sideBySide"""")
        assertTrue(bot.isGitProject("/p/app"))
        assertFalse(bot.isGitProject("/p/docs"))
        assertFalse(bot.isGitProject("/p/new"))
        val draft = BotDraft.from(bot)
        assertEquals(WorktreeMode.SideBySide, draft.worktreeMode)
        fun sent(edit: BotDraft) = edit.body(null).let { body -> assertFalse("cwd" in body); body.getValue("projects").toString() }
        assertEquals("""["/p/app","/p/docs","/p/new"]""", sent(draft.withProject("/p/new")))
        assertEquals("""["/p/app","/p/docs"]""", sent(draft.withProject("/p/docs")))
        assertEquals("""["/p/docs"]""", sent(draft.withoutProject("/p/app")))
        assertEquals("""["/p/docs","/p/app"]""", sent(draft.withDefaultProject("/p/docs")))
        assertEquals("[]", sent(draft.withoutProject("/p/app").withoutProject("/p/docs")))
        assertEquals("\"always\"", draft.copy(worktreeMode = WorktreeMode.Always).body(null).getValue("worktreeMode").toString())
        assertEquals("\"off\"", draft.copy(worktreeMode = WorktreeMode.Off).body(null).getValue("worktreeMode").toString())
        // A new bot on such a host sends the projects it was given, and no mode (the host's default).
        val created = BotDraft(name = "New").withProject("/p/app").body(null)
        assertEquals("""["/p/app"]""", created.getValue("projects").toString())
        assertFalse("worktreeMode" in created || "cwd" in created)
        // An older host has neither: its cwd goes as before, and a mode this app doesn't know is none.
        val old = BotDraft.from(bot(""","cwd":"/p/app","threadWorktrees":true""")).body(null)
        assertFalse("projects" in old || "worktreeMode" in old)
        assertEquals("\"/p/app\"", old.getValue("cwd").toString())
        assertNull(BotDraft.from(bot(""","projects":[],"worktreeMode":"later"""")).worktreeMode)
    }

    @Test fun `shared folders go as the whole map, only names the host takes`() {
        val bot = bot(""","projects":["/p/app","/p/docs"],"projectGitRepos":[true,false],"worktreeMode":"sideBySide",
            "sharedFolders":{"/p/app":["node_modules"]}""")
        val draft = BotDraft.from(bot)
        assertEquals(listOf("node_modules"), draft.sharedFolders("/p/app"))
        fun sent(edit: BotDraft) = edit.body(null).getValue("sharedFolders").toString()
        assertEquals("""{"/p/app":["node_modules",".cache/pip"]}""", sent(draft.withSharedFolder("/p/app", " .cache/pip/ ")))
        assertEquals("""{"/p/app":["node_modules"],"/p/docs":["vendor"]}""", sent(draft.withSharedFolder("/p/docs", "vendor")))
        for (refused in listOf("", "node_modules", "./node_modules", "/abs", "C:\\x", "../up", "a/../b")) assertEquals(draft, draft.withSharedFolder("/p/app", refused))
        assertEquals("node_modules", sharedFolderName("./node_modules"))
        assertEquals("{}", sent(draft.withoutSharedFolder("/p/app", "node_modules")))
        assertEquals("{}", sent(draft.withoutProject("/p/app")))
        // A host before shared folders has none: nothing goes.
        assertFalse("sharedFolders" in BotDraft.from(bot(""","projects":[],"worktreeMode":"off"""")).body(null))
    }

    @Test fun `only the bot's own work in one of its seats gives way to a task that cuts in`() {
        val waiting = task("w", WorkStatus.Waiting)
        val own = task("a", WorkStatus.Working).copy(seat = true)
        val user = task("u", WorkStatus.Working).copy(seat = false)
        assertTrue(givesWay(own))
        assertFalse("a thread the user started holds no seat", givesWay(user))
        // A host that doesn't say goes by the task alone.
        assertTrue(givesWay(task("o", WorkStatus.Working)))
        // Every seat taken by the bot's work and the user's threads: nothing of the bot's own is there to give way.
        assertEquals(listOf(own), listOf(own, user).filter(::givesWay))
        assertTrue(canCutIn(listOf(own, user, waiting), 1))
        assertFalse(canCutIn(listOf(user, user.copy(id = "u2"), waiting), 1))
    }

    @Test fun `a worktree per agent is the bot's setting, shown where its folder is a git repository`() {
        val bot = bot(""","threadWorktrees":true,"gitRepo":true,"work":[
            {"id":"a","status":"working","worktree":{"branch":"codync/fix-login","path":"/w/a"}}, {"id":"b","status":"working"},
            {"id":"c","status":"working","worktree":"codync/x"}, {"id":"d","status":"working","worktree":{"path":"/w/d"}},
            {"id":"e","status":"working","worktree":{"branch":"codync/e","path":null}}]""")
        assertEquals(true, bot.threadWorktrees)
        assertTrue(bot.gitRepo)
        // A worktree this app can't read (no branch) is none; the task still shows.
        assertEquals(listOf(Worktree("codync/fix-login", "/w/a"), null, null, null, Worktree("codync/e")), bot.work.map { it.worktree })
        assertEquals("false", BotDraft.from(bot).copy(threadWorktrees = false).body(null).getValue("threadWorktrees").toString())
        // An older host has neither: no switch, and a save leaves it out.
        assertNull(bot().threadWorktrees)
        assertFalse(bot().gitRepo)
        assertFalse("threadWorktrees" in BotDraft.from(bot()).body(null))
    }

    @Test fun `a host before 2_57 says needsInput and error, read as needsYou and failed, stored rows too`() {
        val old = bot(""","status":"needsInput","outside":{"status":"error","startedAt":null}""")
        assertEquals("needsYou" to "failed", old.status to old.outsideStatus)
        assertEquals("failed", bot(""","status":"error"""").status)
        assertEquals("needsYou", WireJson.decodeFromString(WidgetBot.serializer(), """{"id":"a","name":"A","status":"needsInput"}""").status)
        // A row stored as the computer sent it reads back in today's words.
        val stored = WireJson.decodeFromString(Bot.serializer(), """{"id":"b","name":"Bot","status":"needsInput","outside":{"status":"needsInput"}}""")
        assertEquals("needsYou" to "needsYou", stored.status to stored.outsideStatus)
        assertTrue(stored.isWorking)
        // Today's words and the others stay as they are.
        assertEquals(listOf("idle", "working", "needsYou", "failed", "paused"), listOf("idle", "working", "needsYou", "failed", "paused").map(::botStatus))
    }

    @Test fun `group by status puts a bot under what it needs first, then unseen, then working, else idle`() {
        assertEquals(StatusGroup.NeedsYou, bot(""","status":"idle","outside":{"status":"needsYou"}""").statusGroup)
        // Falls back to its chat's status with no outside; a card's amber dot, or a thread that asks, needs you too.
        assertEquals(StatusGroup.NeedsYou, bot(""","status":"needsYou"""").statusGroup)
        assertEquals(StatusGroup.NeedsYou, bot(""","dot":"needsYou"""").statusGroup)
        assertEquals(StatusGroup.NeedsYou, bot("").copy(work = listOf(WorkTask("t", status = WorkStatus.NeedsYou))).statusGroup)
        // Unseen (a failed turn too) before working.
        assertEquals(StatusGroup.Unread, bot(""","status":"working","dot":"unread"""").statusGroup)
        assertEquals(StatusGroup.Unread, bot(""","dot":"failed"""").statusGroup)
        assertEquals(StatusGroup.Working, bot(""","status":"idle","outside":{"status":"working"}""").statusGroup)
        assertEquals(StatusGroup.Working, bot("").copy(work = listOf(WorkTask("t", status = WorkStatus.Working))).statusGroup)
        // Waiting work alone, or nothing: idle.
        assertEquals(StatusGroup.Rest, bot("").copy(work = listOf(WorkTask("t", status = WorkStatus.Waiting))).statusGroup)
        assertEquals(StatusGroup.Rest, bot(""","status":"failed"""").statusGroup)
        assertEquals(listOf("Idle", "Done"), listOf(StatusGroup.Rest.title(bots = true), StatusGroup.Rest.title(bots = false)))
    }

    @Test fun `grouped by status, threads stand under needs you, unread, working, waiting, done with no recent`() {
        val home = bot(""","cwd":"/home/me"""").copy(work = listOf(
            WorkTask("old", "Old", WorkStatus.Done, createdAt = 1),
            WorkTask("asks", "Asks", WorkStatus.NeedsYou, createdAt = 2),
            WorkTask("runs", "Runs", WorkStatus.Working, createdAt = 3),
            WorkTask("seen", "Seen", WorkStatus.Failed, createdAt = 4, dot = NotificationDot.Failed),
            WorkTask("queued", "Queued", WorkStatus.Waiting, createdAt = 5),
            WorkTask("new", "New", WorkStatus.Done, createdAt = 6, dot = NotificationDot.Unread),
            WorkTask("runs2", "Runs too", WorkStatus.Working, createdAt = 7),
            // A bot-started thread whose status doesn't show counts as done.
            WorkTask("quiet", "Quiet", WorkStatus.Working, createdAt = 8, origin = ThreadOrigin.Bot),
        ))
        val sections = threadSections(listOf(home), { it }, { it.id }, { "Mac" }, ThreadGrouping.Status)
        assertEquals(listOf("asks"), sections.needsYou.map { it.task.id })
        assertEquals(listOf("Unread" to listOf("new", "seen"), "Working" to listOf("runs2", "runs"), "Waiting" to listOf("queued"), "Done" to listOf("quiet", "old")),
            sections.byStatus.map { (group, rows) -> group.title(bots = false) to rows.map { it.task.id } })
        assertTrue(sections.groups.isEmpty() && sections.recent.isEmpty())
        // An empty group doesn't show.
        assertEquals(listOf("Done"), threadSections(listOf(home.copy(work = home.work.take(1))), { it }, { it.id }, { "Mac" }, ThreadGrouping.Status).byStatus.map { it.first.title(bots = false) })
    }

    @Test fun `a bot stands outside its chat as the host says, else as its chat`() {
        val busy = bot(""","status":"idle","startedAt":4,"outside":{"status":"working","startedAt":9}""")
        assertEquals(Outside("working", 9), busy.outside)
        assertEquals("working" to 9L, busy.outsideStatus to busy.outsideStartedAt)
        assertEquals(Outside("needsYou"), bot(""","outside":{"status":"needsYou","startedAt":null}""").outside)
        // An older host, or an `outside` this app can't read: the chat's own.
        for (absent in listOf("", ""","outside":null""", ""","outside":"working"""", ""","outside":{}""", ""","outside":{"status":7}""", ""","outside":[1]""")) {
            val old = bot(""","status":"working","startedAt":4$absent""")
            assertNull(absent, old.outside)
            assertEquals(absent, "working" to 4L, old.outsideStatus to old.outsideStartedAt)
        }
        assertEquals(busy, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), busy)).jsonObject))
        // The widgets read it too: a bot whose tasks work after its chat's turn reads as working.
        assertEquals(listOf("working"), widgetBots(mapOf("c" to listOf(busy))).map { it.status })
    }

    @Test fun `the host says which tasks take a message`() {
        val tasks = work("""[{"id":"a","status":"working","thread":"t","talk":true,"talkFiles":true,"folder":"/Users/kai/code/app"},
            {"id":"b","status":"working","thread":"t2","talk":false,"source":{"kind":"routine","id":"r"}}, {"id":"c","status":"waiting","folder":null}]""")
        assertEquals(listOf(true, false, false), tasks.map { it.talk })
        assertEquals(listOf(true, false, false), tasks.map { it.talkFiles })
        assertEquals(listOf("/Users/kai/code/app", null, null), tasks.map { it.folder })
        assertEquals(listOf(true, false), work("""[{"id":"o","status":"working","folder":"/h/.codync/threads/1","ownFolder":true},{"id":"p","status":"working"}]""").map { it.ownFolder })
    }

    @Test fun `a task says where it works, the branch for one in a worktree of its own`() {
        val home = "/Users/kai"
        val folder = WorkTask("a", status = WorkStatus.Working, folder = "/Users/kai/code/app")
        assertEquals(WhereLine(WhereKind.Folder, "~/code/app", "/Users/kai/code/app"), whereLine(folder, home))
        val tree = folder.copy(worktree = Worktree("codync/fix-login", "/w/a"), folder = "/w/a/server")
        assertEquals(WhereLine(WhereKind.Branch, "codync/fix-login", "/w/a/server"), whereLine(tree, home))
        // An older host names the worktree alone: its top is what copies; one with no path copies nothing.
        assertEquals("/w/a", whereLine(tree.copy(folder = null), home)?.path)
        assertNull(whereLine(tree.copy(folder = null, worktree = Worktree("codync/x")), home)?.path)
        assertNull(whereLine(task("w", WorkStatus.Waiting), home))
        // The folder Codync made for a thread without a bot: a phrase, its path still the one to copy.
        assertEquals(WhereLine(WhereKind.Own, "Own folder", "/Users/kai/.codync/threads/1"),
            whereLine(folder.copy(folder = "/Users/kai/.codync/threads/1", ownFolder = true), home))
        assertEquals("folder" to "arrow.triangle.branch", WhereKind.Folder.symbol to WhereKind.Branch.symbol)
    }

    @Test fun `a folder starts at the computer's home`() {
        assertEquals("~", homeRelative("/Users/kai", "/Users/kai/"))
        assertEquals("~/code/app", homeRelative("/home/kai/code/app", "/home/kai"))
        assertEquals("~/app", homeRelative("/root/app", "/root"))
        assertEquals("""~\code\app""", homeRelative("""C:\Users\kai\code\app""", """C:\Users\kai"""))
        // Another folder that only starts the same, anywhere else, and a computer that names no home: as it is.
        assertEquals("/Users/kaito/site", homeRelative("/Users/kaito/site", "/Users/kai"))
        assertEquals("/Users/Shared/site", homeRelative("/Users/Shared/site", "/Users/kai"))
        assertEquals("/var/www/site", homeRelative("/var/www/site", "/Users/kai"))
        assertEquals("/tmp", homeRelative("/tmp", ""))
    }

    @Test fun `a thread's draft goes with its bot`() {
        assertEquals("b/item/i", threadDraftKey("b", "i"))
        assertTrue(threadDraftKey("b", "i").startsWith("b/"))
    }

    @Test fun `a thread shows what it put in the chat where it came`() {
        fun entry(id: String, at: Long, thread: String? = null, botId: String = "b") = Entry(id, 1, botId, 1, "agent", createdAt = at,
            data = JsonObject(thread?.let { mapOf("thread" to JsonObject(mapOf("id" to JsonPrimitive(it)))) } ?: emptyMap()))
        val own = listOf(entry("t1", 10, botId = "thread-1"), entry("t2", 30, botId = "thread-1"))
        val chat = listOf(entry("c1", 5, "thread-1"), entry("c2", 20, "thread-1"), entry("c3", 21), entry("c4", 30, "thread-1"), entry("c5", 31, "thread-2"))
        // The thread's own first at the same moment; the chat's own and another thread's stay in the chat.
        assertEquals(listOf("c1", "t1", "c2", "t2", "c4"), sharing(own, chat, "thread-1").map { it.id })
        assertEquals(listOf("t1", "t2"), sharing(own, chat, "thread-9").map { it.id })
    }

    @Test fun `a bot's folder is a repository, isn't one, or the computer has no git`() {
        assertEquals(GitState.Repo, gitState(bot(""","threadWorktrees":true,"gitRepo":true,"gitInstalled":true""")))
        assertEquals(GitState.None, gitState(bot(""","threadWorktrees":true,"gitRepo":false,"gitInstalled":true""")))
        assertEquals(GitState.Missing, gitState(bot(""","threadWorktrees":true,"gitInstalled":false""")))
        // A host that doesn't say whether git is installed has it; one from before worktrees says nothing.
        assertEquals(GitState.None, gitState(bot(""","threadWorktrees":false""")))
        assertEquals(GitState.Repo, gitState(bot(""","threadWorktrees":false,"gitRepo":true,"gitInstalled":null""")))
        assertNull(gitState(bot()))
        assertEquals("Git isn't installed on this computer", GitState.Missing.title)
    }

    @Test fun `a thread's transcript is what the thread was told first, then the rest without what was taken back`() {
        fun entry(id: String, kind: String, data: String = "{}") =
            Entry(id, id.drop(1).toLong(), "thread-1", 1, kind, data = Json.parseToJsonElement(data).jsonObject)
        val told = entry("e1", "user", """{"text":"Fix login","from":"host"}""")
        val tool = entry("e2", "tool")
        val mine = entry("e3", "user", """{"text":"Also the tests","status":"queued"}""")
        val removed = entry("e4", "user", """{"text":"Never mind","status":"cancelled","removed":true}""")
        // What the host told it later (a session that starts again) stays in its place.
        val again = entry("e5", "user", """{"text":"Pick it up again","from":"host"}""")
        // An option pressed on its card waits on that card, not in the thread.
        val pressed = entry("e6", "user", """{"text":"Ship","status":"queued","from":"decision"}""")
        assertEquals(ThreadTranscript(told, listOf(tool, mine, again)), threadTranscript(listOf(told, tool, mine, removed, again, pressed)))
        assertEquals(listOf(true, false, false, true), listOf(told, tool, mine, again).map { it.isToldToThread })
        assertEquals(ThreadTranscript(null, listOf(tool)), threadTranscript(listOf(tool)))
        assertEquals(ThreadTranscript(null, emptyList()), threadTranscript(emptyList()))
    }

    @Test fun `another thread's message names its sender and is never what the thread was told`() {
        val sibling = Entry("e1", 1, "thread-1", 1, "user", data = Json.parseToJsonElement(
            """{"text":"I split auth.rs.","from":"host","fromThread":{"taskId":"t7","title":"Refactor"}}""").jsonObject)
        assertEquals(ThreadTranscript(null, listOf(sibling)), threadTranscript(listOf(sibling)))
    }

    @Test fun `what the chat passed on is quoted in the thread, never queued over its composer`() {
        fun entry(id: String, data: String) =
            Entry(id, id.drop(1).toLong(), "thread-1", 1, "user", data = Json.parseToJsonElement(data).jsonObject)
        val told = entry("e1", """{"text":"Fix login","from":"host"}""")
        val mine = entry("e2", """{"text":"Also the docs","status":"queued"}""")
        val passed = entry("e3", """{"text":"And the tests","from":"host","relay":true,"status":"queued"}""")
        val thread = threadTranscript(listOf(told, mine, passed))
        assertEquals(listOf(mine), thread.queue(working = true))
        assertEquals(listOf(passed), thread.hidingQueue(working = true))
        assertEquals(emptyList<Entry>(), thread.queue(working = false))
        assertEquals(listOf(mine, passed), thread.hidingQueue(working = false))
    }

    @Test fun `a thread's background work decodes, and survives the mirror's copy`() {
        val bot = bot(""","work":[{"id":"w","status":"working","background":[
            {"id":"a","kind":"workflow","name":"probe","activity":"Count: two","startedAt":7},
            {"id":"b","kind":"timer","name":"wait","startedAt":8}]}]""")
        assertEquals(listOf(BackgroundTask("a", "probe", "Count: two", 7), BackgroundTask("b", "wait", startedAt = 8)),
            bot.work.single().background)
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
        assertTrue(work("""[{"id":"w","status":"working"}]""").single().background.isEmpty())
    }

    @Test fun `a working thread's phase decodes, one this app doesn't know is none, and it survives the mirror's copy`() {
        val bot = bot(""","work":[{"id":"a","status":"working","phase":"awaiting","awaiting":"chat","next":"chat"},
            {"id":"b","status":"working","phase":"future","awaiting":"someone"}]""")
        assertEquals(listOf(ThreadPhase.Awaiting to ThreadAwaiting.Chat, null to null), bot.work.map { it.phase to it.awaiting })
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a thread's pull request decodes, one it can't read is none, and it survives the mirror's copy`() {
        val bot = bot(""","work":[
            {"id":"a","status":"done","pr":{"number":684,"url":"https://github.com/o/r/pull/684","state":"merged","checks":"passing","review":"approved"}},
            {"id":"b","status":"done","pr":{"number":7,"url":"https://github.com/o/r/pull/7","state":"draft","checks":"weird"}},
            {"id":"c","status":"done","pr":{"number":8,"url":"javascript:x","state":"open"}},
            {"id":"d","status":"done","pr":{"number":9,"url":"https://github.com/o/r/pull/9","state":"reopened"}},
            {"id":"e","status":"done"}]""")
        assertEquals(PullRequest(684, "https://github.com/o/r/pull/684", PullState.Merged, PullChecks.Passing, PullReview.Approved), bot.work[0].pr)
        assertEquals(PullRequest(7, "https://github.com/o/r/pull/7", PullState.Draft), bot.work[1].pr)
        assertTrue("a link that isn't https, an unknown state and an older host: none", bot.work.drop(2).all { it.pr == null })
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a pull request's label names its state, checks and review`() {
        val pr = PullRequest(7, "https://github.com/o/r/pull/7", PullState.Open, PullChecks.Failing, PullReview.ChangesRequested)
        assertEquals("Pull request #7, In review, Checks failing, Changes requested", pr.label { it })
        assertEquals("Pull request #8, Merged", pr.copy(number = 8, state = PullState.Merged, checks = null, review = null).label { it })
    }

    @Test fun `refreshThreadPr's answer gives the pull request, none, or none it can't read`() {
        val answer = { json: String -> shownPull(Json.parseToJsonElement(json)) }
        assert(answer("""{"pr":{"number":3,"url":"https://github.com/o/r/pull/3","state":"closed"}}""") == ShownPull(PullRequest(3, "https://github.com/o/r/pull/3", PullState.Closed)))
        assertNull(answer("""{"pr":null}""").pr)
        assertNull(answer("""{"pr":{"number":3,"url":"http://x","state":"open"}}""").pr)
    }

    @Test fun `a thread's context decodes, one without a window or unreadable is none, and it survives the mirror's copy`() {
        val bot = bot(""","work":[
            {"id":"a","status":"done","context":{"used":176000,"size":200000}},
            {"id":"b","status":"done","context":{"used":5,"size":0}},
            {"id":"c","status":"done","context":"full"},
            {"id":"d","status":"done"}]""")
        val context = requireNotNull(bot.work[0].context)
        assertEquals(88, context.percent)
        assertEquals("176k of 200k tokens", context.line { it })
        assertTrue("no window, unreadable, an older host: none", bot.work.drop(1).all { it.context == null })
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a thread on a fallback reads the login it runs on`() {
        val tasks = work("""[{"id":"a","title":"A","status":"working","runsOn":"claude","runsOnLogin":"work"},
            {"id":"b","title":"B","status":"working","runsOn":"claude","model":{"id":"opus","options":{}},"loginProfile":"home"},
            {"id":"c","title":"C","status":"working","runsOn":"claude"}]""")
        assertEquals(listOf("work", "home", null), tasks.map { it.runningLogin })
    }

    @Test fun `a context never reads past full`() {
        assertEquals(100, WorkContext(300_000, 200_000).percent)
    }

    @Test fun `a thread's ring reads the plan the host picked, and one it can't read is none`() {
        val bot = bot(""","work":[
            {"id":"a","status":"working","plan":{"id":"seven_day","label":"Weekly","percent":42,"level":"low","resetsAt":5}},
            {"id":"b","status":"working","plan":{"id":"five_hour","label":"5-hour","percent":100,"level":"exhausted","outOfDate":true}},
            {"id":"c","status":"working","plan":{"id":"x","label":"X","percent":1,"level":"newer"}},
            {"id":"d","status":"working"}]""")
        assertEquals(PlanRing("seven_day", "Weekly", 42, PlanRing.Level.Low, resetsAt = 5), bot.work[0].plan)
        assertEquals("Weekly · 42% used", bot.work[0].plan?.line { it })
        assertEquals(PlanRing.Level.Exhausted to true, bot.work[1].plan?.let { it.level to it.outOfDate })
        assertEquals("named as the Usage tab names it", "Session · 100% used", bot.work[1].plan?.line { it })
        assertTrue("a level from a newer host, or none: no ring", bot.work.drop(2).all { it.plan == null })
        assertEquals(4, bot.work.size)
        assertEquals(bot, HostClient.decode(Json.parseToJsonElement(WireJson.encodeToString(Bot.serializer(), bot)).jsonObject))
    }

    @Test fun `a plan window's color follows the usage guard`() {
        assertEquals(listOf(PlanRing.Level.Low, PlanRing.Level.Near, PlanRing.Level.Near, PlanRing.Level.Exhausted),
            listOf(75.0, 75.5, 99.9, 100.0).map(PlanRing.Level::of))
    }

    @Test fun `a thread's header offers Try again after a failure`() {
        val failed = task("a", WorkStatus.Failed)
        assertEquals(WorkAction.Retry, quickAction(failed, listOf(failed), null))
        val working = task("b", WorkStatus.Working)
        assertNull("Stop is the composer's", quickAction(working, listOf(working), null))
    }

    @Test fun `a routine's run is renamed only where its host renames it, and another bot's request never`() {
        // On a host whose routine runs take messages, then on an older one.
        fun renamed(source: WorkSource?) = listOf(true, false).map { task("a", WorkStatus.Done).copy(source = source).canRename(it) }
        assertEquals("the bot's own and the user's", listOf(true, true), renamed(null))
        assertEquals("a host before 2.63.0 refuses it", listOf(true, false), renamed(WorkSource(SourceKind.Routine, "r")))
        assertEquals("its owner named it", listOf(false, false), renamed(WorkSource(SourceKind.Request, "bot-2")))
    }

    @Test fun `a box held for usage says so`() {
        val waiting = task("a", WorkStatus.Waiting)
        assertFalse(heldByUsage(listOf(waiting.copy(wait = WorkWait(WaitKind.Next)))))
        assertTrue(heldByUsage(listOf(waiting.copy(wait = WorkWait(WaitKind.Usage)))))
    }

    @Test fun `a thread's plan reading is its agent's login`() {
        val report = UsageReport(listOf(UsageProvider("claude", "Claude Code", listOf(UsageWindow("seven_day", "Weekly", 92.0)),
            loginProfiles = listOf(UsageLoginProfile("work", "Work", listOf(UsageWindow("seven_day", "Weekly", 10.0)))))))
        assertEquals(92.0, report.login("claude", null)?.second?.limits?.single()?.percent)
        assertEquals(10.0, report.login("claude", "work")?.second?.limits?.single()?.percent)
        assertNull(report.login("codex", null))
    }
}
