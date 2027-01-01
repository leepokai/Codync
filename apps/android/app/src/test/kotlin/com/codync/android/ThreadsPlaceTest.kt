package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.Computer
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.NotificationDot
import com.codync.android.core.OlderThread
import com.codync.android.core.OlderThreads
import com.codync.android.core.ThreadReference
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The Threads tab, from launch to launch: the thread opened last, or a new one (iOS `ThreadsTabTests`). */
@OptIn(ExperimentalCoroutinesApi::class)
class ThreadsPlaceTest {
    private val offline = AppState(Computer("mac", "Mac", "mac"), loading = false)
    /** Ada's computer as this phone has it, and the account the tab is in. */
    private val mac = MutableStateFlow(offline)
    private val account = MutableStateFlow(AccountContext())

    private fun task(id: String, status: WorkStatus = WorkStatus.Done, thread: Boolean = true, dot: NotificationDot? = null) =
        WorkTask(id, title = id, status = status, thread = "th-$id".takeIf { thread }, createdAt = 1, dot = dot)

    private fun thread(name: ThreadReference.Name) = ThreadReference("mac", "ada", name)
    private fun named(task: String) = thread(ThreadReference.Name.Task(task))

    /** The computer is reached, and says what Ada works on. */
    private fun connect(vararg work: WorkTask) = say(offline.copy(bots = listOf(Bot("ada", work = work.toList())), rosterLoaded = true, mirrorRevision = 5,
        hello = buildJsonObject { put("rev", 5) }, connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct)))
    private fun say(state: AppState) { mac.value = state }

    private fun change(to: (ThreadsPlace) -> ThreadsPlace) = account.update { it.copy(threads = to(it.threads)) }
    private fun show(thread: ThreadReference) = change { it.showing(thread, listOf(mac.value).held(thread)) }
    private fun start() = change { it.starting(listOf(mac.value).haveNewWords()) }
    private fun leave() = change { it.left(listOf(mac.value).haveNewWords()) }
    private fun write(words: String) = mac.update { it.copy(drafts = mapOf(NEW_THREAD_DRAFT to ComposerDraft(NEW_THREAD_DRAFT, words))) }
    private suspend fun find(look: suspend (ThreadReference) -> Unit = {}) = account.findThread({ listOf(mac.value) }, look)

    /** The app starts again with what it kept. */
    private fun relaunch() {
        val kept = Json.decodeFromString<KeptThreads>(Json.encodeToString(account.value.threads.kept))
        account.value = AccountContext(threads = kept.place.reopened(listOf(mac.value)))
    }

    /** What the tab shows. */
    private val page: String get() = when (val page = account.value.threads.page(listOf(mac.value))) {
        ThreadsPage.New -> "new"
        ThreadsPage.Awaited -> "awaited"
        is ThreadsPage.Thread -> page.task.id
    }

    @Test fun theNextLaunchOpensTheThreadShownLast() {
        assertEquals("there was none yet", "new", page)
        connect(task("t1"), task("t2"))
        show(named("t1"))
        relaunch()
        assertEquals("t1", page)
        assertNull("nothing to look for", account.value.threads.awaited)
    }

    @Test fun aThreadThatIsGoneMakesWayForANewOne() = runTest {
        show(named("gone"))
        find { error("its computer hasn't said what it has") }
        assertEquals("awaited", page)
        connect(task("t2"))
        var asked = 0
        find { asked++ }
        assertEquals("looked for among the older ones too", 1, asked)
        assertEquals("new", page)
        assertNull(account.value.threads.kept.last)
    }

    @Test fun anAccountThatClosesKeepsItsThread() = runTest {
        connect(task("t1"))
        show(named("t1"))
        assertEquals("its computers close before it does", ThreadsPage.Awaited, account.value.threads.page(emptyList()))
        show(named("old"))
        account.findThread({ emptyList() }) { error("nobody is there to ask") }
        assertEquals(named("old"), account.value.threads.kept.last)
    }

    @Test fun aNotificationsThreadIsFoundAmongTheOlderOnesToo() = runTest {
        show(thread(ThreadReference.Name.Thread("th-1")))
        assertEquals("awaited", page)
        connect()
        find { mac.update { it.copy(olderThreads = OlderThreads(stale = true).found(OlderThread("ada", task("1")))) } }
        assertEquals("1", page)
        assertEquals(named("1"), account.value.threads.kept.last)
    }

    @Test fun anotherThreadPickedWhileOneIsLookedForStays() = runTest {
        connect(task("t1"))
        show(named("old"))
        find { show(named("t1")) }
        assertEquals("t1", page)
    }

    @Test fun aLinkToTheThreadThatShowsStartsItsPageAnew() {
        connect(task("t1"), task("t2"))
        show(named("t1"))
        fun openings(open: ThreadsPlace.() -> ThreadsPlace) = account.value.threads.let { it.open().opening - it.opening }
        assertEquals(1, openings { showingByLink(thread(ThreadReference.Name.Thread("th-t1")), task("t1")) })
        assertEquals("another one is a new page anyway", 0, openings { showingByLink(named("t2"), task("t2")) })
        assertEquals("picked in the list, it stays as it was", 0, openings { showing(named("t1"), task("t1")) })
        assertEquals("behind a new thread none shows", 0, openings { starting(words = false).showingByLink(named("t1"), task("t1")) })
    }

    @Test fun aNewThreadKeepsItsPlaceOnlyWithWordsInIt() {
        connect(task("t1"))
        show(named("t1"))
        start()
        assertEquals("new", page)
        leave()
        assertEquals("t1", page)

        start()
        write("Fix the login")
        leave()
        assertEquals("new", page)
        relaunch()
        assertEquals("new", page)
        write(" ")
        relaunch()
        assertEquals("t1", page)
    }

    @Test fun whatIsPickedForANewThreadStaysWithItsWords() {
        connect(task("t1"))
        show(named("t1"))
        val picked = NewThreadChoice("mac", "ada", cwd = "/work/site")
        start()
        change { it.copy(picked = picked) }
        write("Fix the login")
        show(named("t1"))
        start()
        assertEquals(picked, account.value.threads.picked)
        relaunch()
        assertEquals("new", page)
        assertEquals(picked, account.value.threads.picked)

        write("")
        leave()
        start()
        assertNull("without a word it starts over", account.value.threads.picked)
        change { it.copy(picked = picked).taking(named("t9")) }
        assertNull("sent, the next one starts over", account.value.threads.picked)
    }

    @Test fun aThreadDroppedOrItsBotOrComputerRemovedLeavesTheTab() {
        connect(task("t1"), task("t2"), task("t3"))
        show(named("t1"))
        change { place -> place.without { it == named("t2") } }
        assertEquals("another thread was dropped", "t1", page)
        change { place -> place.without { it == named("t1") } }
        assertEquals("new", page)
        show(named("t3"))
        mac.update { it.copy(bots = listOf(Bot("ada", deleted = true))) }
        assertEquals("new", page)
        connect(task("t4"))
        show(named("t4"))
        change { place -> place.without { it.computerId == "mac" } }
        assertEquals("new", page)
    }

    @Test fun aBotIsGoneOnlyOnceItsComputerHasSaidAll() {
        assertFalse("its computer hasn't answered yet", listOf(offline).hasLost(named("t1")))
        connect(task("t1"))
        assertFalse(listOf(mac.value).hasLost(named("t1")))
        mac.update { it.copy(bots = emptyList()) }
        assertTrue(listOf(mac.value).hasLost(named("t1")))
    }

    @Test fun aStartedThreadTakesTheTabOnceItRuns() = runTest {
        connect(task("t1"))
        val sent = launch { account.showOnceItRuns(named("t9"), mac, most = 10_000) }
        runCurrent()
        connect(task("t9", WorkStatus.Waiting, thread = false))
        runCurrent()
        assertEquals("new", page)
        connect(task("t9", WorkStatus.Working))
        sent.join()
        assertEquals("t9", page)
        assertEquals("not once the time was up", 0, testScheduler.currentTime)
    }

    @Test fun aStartedThreadThatWaitsBehindOthersShowsThatItWaits() = runTest {
        connect(task("t9", WorkStatus.Waiting, thread = false))
        account.showOnceItRuns(named("t9"), mac, most = 10_000)
        assertEquals("t9", page)
        assertEquals(10_000, testScheduler.currentTime)
    }

    @Test fun aThreadStartedAndLeftIsThereOnTheWayBack() = runTest {
        connect(task("t1"))
        val sent = launch { account.showOnceItRuns(named("t9"), mac, most = 10_000) }
        runCurrent()
        leave()
        assertEquals("awaited", page)
        connect(task("t9", WorkStatus.Working))
        sent.join()
        find()
        assertEquals("t9", page)
    }

    @Test fun aThreadPickedMeanwhileStaysInTheTab() = runTest {
        connect(task("t1"))
        val sent = launch { account.showOnceItRuns(named("t9"), mac, most = 10_000) }
        runCurrent()
        show(named("t1"))
        connect(task("t1"), task("t9", WorkStatus.Working))
        sent.join()
        assertEquals("t1", page)
    }

    @Test fun theListsButtonSpeaksForTheThreadsThatDontShow() {
        connect(task("t1", WorkStatus.NeedsYou, dot = NotificationDot.NeedsYou), task("t2", dot = NotificationDot.Unread))
        val roster = listOf(WorkingBot(mac.value, mac.value.bots.first()))
        show(named("t1"))
        assertEquals(NotificationDot.Unread, account.value.threads.others(roster))
        start()
        assertEquals(NotificationDot.NeedsYou, account.value.threads.others(roster))
    }

    @Test fun whatOpenedOverAThreadLeavesWithIt() {
        connect(task("plan"), task("t1"), task("t2"))
        val opened = { show(named("plan")); change { it.copy(over = listOf("t1", "t2")) } }
        opened()
        change { place -> place.without { it == named("t1") } }
        assertEquals("the ones over a dropped one too", emptyList<String>(), account.value.threads.over)
        assertEquals("plan", page)
        for (next in listOf<() -> Unit>({ show(named("t2")) }, { start() })) {
            opened()
            next()
            assertEquals(emptyList<String>(), account.value.threads.over)
        }
    }

    @Test fun nothingSaysThatNoThreadCanStartWhileAComputerMayStillSaySo() {
        assertTrue("it hasn't answered this launch", listOf(offline.copy(bots = listOf(Bot("ada")), rosterLoaded = true)).waitForStarts())
        connect()
        assertFalse(listOf(mac.value).waitForStarts())
        assertFalse("it can't be reached", listOf(offline.showing(LinkState.ComputerOffline(null))).waitForStarts())
    }
}
