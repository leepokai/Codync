package com.codync.android

import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import com.codync.android.core.AgentCommand
import com.codync.android.core.Artifact
import com.codync.android.core.ArtifactCache
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.HostRoute
import com.codync.android.core.LinkState
import com.codync.android.core.ThreadSetup
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.artifactDraftKey
import com.codync.android.core.threadDraftKey
import com.codync.android.design.SCREEN_HEADER_HEIGHT
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

/**
 * A chat's, a thread's and an artifact's message box over the keyboard of a small phone (docs/guides/composer.md#on-a-small-phone):
 * a page as wide as one of 360 by 640 dp and as high as its keyboard leaves it, in the place of that phone.
 */
@RunWith(Parameterized::class)
class SmallPhoneBoxTest(private val round: Int) {
    private val began = System.nanoTime()
    private val bars = java.util.concurrent.CopyOnWriteArrayList<String>()
    private val busy = java.util.concurrent.atomic.AtomicBoolean(false)
    private fun now() = (System.nanoTime() - began) / 1_000_000
    /** Every other round on a busy device. */
    @org.junit.Before fun load() {
        if (round % 2 == 0) { busy.set(true); repeat(6) { Thread { var x = 0L; while (busy.get()) x++ }.start() } }
    }
    @org.junit.After fun unload() {
        busy.set(false)
        android.util.Log.i("BoxProbe", "round $round bars $bars")
    }
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private var header = 0.dp
    /** What the app had to report before the page opened. */
    private var reported = emptySet<JsonObject>()

    /** The list took all the room there was: the box under it showed neither what was typed nor its buttons. */
    @Test fun aLongListOfCommandsLeavesTheBoxWhole() {
        open(Bot("small", "Scout", agentCommands = COMMANDS), "/")
        theBoxIsWhole()
        showWhole("Side question", "New session")
    }

    fun aListOfCommandsShowsWhatThereIsRoomFor() {
        open(Bot("small", "Scout", agentCommands = COMMANDS), "/", under = 100.dp)
        compose.onNodeWithContentDescription("Side question").assertIsDisplayed()
        compose.onNodeWithContentDescription("Send").assertIsDisplayed()
        assertEquals(0, cutsReported())
    }

    /** What nothing that gives way can help: the box is cut, and PostHog hears of it. */
    fun aScreenShorterThanTheBoxIsReported() {
        open(Bot("small", "Scout"), "And the tests", under = (-20).dp)
        assertEquals(1, cutsReported())
    }

    fun aLongMessageStaysUnderTheHeader() {
        open(Bot("small", "Scout"), LINES)
        theBoxIsWhole()
    }

    fun aLongMessageInAThreadStaysUnderTheHeader() {
        open(Bot("small", "Scout", work = listOf(THREAD)), LINES, thread = THREAD)
        theBoxIsWhole()
    }

    fun aLongMessageAboutAnArtifactStaysUnderTheHeader() {
        open(Bot("small", "Scout"), LINES, artifact = REPORT)
        // Until then the box is folded into this button.
        compose.onNodeWithContentDescription("Message about “${REPORT.title}”").performClick()
        theBoxIsWhole()
    }

    @Test fun aMentionInALongMessageLeavesTheBoxWhole() {
        open(Bot("small", "Ship room", kind = "group", members = MEMBERS.map(Bot::id)), "$LINES @", MEMBERS)
        theBoxIsWhole()
        showWhole("Bot 1", "Bot 2")
    }

    fun messagesThatWaitLeaveTheBoxWhole() {
        open(Bot("small", "Scout", status = "working"), "And the tests", entries = WAITING)
        theBoxIsWhole()
        compose.onNodeWithText("Then check number 1").assertIsDisplayed()
    }

    /** One of them kept its row, and covered the header for it, where the list and the box alone stay under that. */
    fun messagesThatWaitLeaveTheirRowToAMention() {
        open(Bot("small", "Ship room", kind = "group", status = "working", members = MEMBERS.map(Bot::id)), "@", MEMBERS, WAITING)
        theBoxIsWhole()
        showWhole("Bot 1", "Bot 2")
        compose.onNodeWithText("Then check number 1").assertIsNotDisplayed()
        val list = compose.onNodeWithContentDescription("Bot 1").getUnclippedBoundsInRoot()
        assertTrue("$list starts under the header, at $header", list.top >= header)
    }

    /** In a thread the model's chip stands in a row, which asks how wide it would be with no height to go by: the app closed there. */
    @Test fun aListInAThreadLeavesItsBoxWhole() {
        open(Bot("small", "Scout", agentCommands = COMMANDS, work = listOf(THREAD)), "/", thread = THREAD)
        theBoxIsWhole()
        compose.onNodeWithContentDescription("Model").assertIsDisplayed()
        showWhole("check-1", "check-2")
    }

    /**
     * The chat with [bot], or its [thread] or [artifact], on a computer that says which model a thread runs on, with room for [under]
     * below its header.
     */
    private fun open(bot: Bot, draft: String, others: List<Bot> = emptyList(), entries: List<Entry> = emptyList(), thread: WorkTask? = null,
        artifact: Artifact? = null, under: Dp = UNDER_HEADER) {
        val store = previewStore()
        val key = thread?.let { threadDraftKey(bot.id, it.id) } ?: artifact?.let { artifactDraftKey(bot.id, it.id) } ?: bot.id
        val state = AppState(previewComputer, loading = false, selectedBot = bot.id, bots = others + bot, entries = entries,
            historyEnd = mapOf(bot.id to HistoryEnd.Complete), drafts = mapOf(key to ComposerDraft(key, draft)),
            hello = thread?.let { buildJsonObject { put("threadModel", true) } },
            artifacts = artifact?.let { ArtifactCache().store(it, "<p>${it.title}</p>") } ?: ArtifactCache(),
            connection = LinkState.Ready(HostRoute.Direct), actualConnection = LinkState.Ready(HostRoute.Direct))
        compose.runOnUiThread {
            reported = Analytics.pending.toSet()
            compose.activity.setContent {
                Hosted {
                    val density = androidx.compose.ui.platform.LocalDensity.current
                    val top = WindowInsets.statusBars.getTop(density)
                    val nav = WindowInsets.navigationBars.getBottom(density)
                    val ime = WindowInsets.ime.getBottom(density)
                    androidx.compose.runtime.SideEffect { bars += "${now()}ms status $top nav $nav ime $ime" }
                    header = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() +
                        if (artifact == null) GLASS_HEADER_HEIGHT else SCREEN_HEADER_HEIGHT
                    Box(Modifier.size(360.dp, header + under).consumeWindowInsets(WindowInsets.navigationBars.union(WindowInsets.ime))) {
                        when {
                            thread != null -> ThreadChat(bot, thread.id, state, store, inDetails = false, openDetails = null, openArtifact = {},
                                openThread = {}, back = {})
                            artifact != null -> ArtifactViewer(OpenArtifact(bot.id, artifact.id, artifact.title, artifact.entryId), bot, state, store) {}
                            else -> ChatScreen(state, store, {})
                        }
                    }
                }
            }
        }
    }

    /** These [rows] of the list over the box show, what stands under their names too. */
    private fun showWhole(vararg rows: String) = rows.forEach {
        val row = compose.onNodeWithContentDescription(it).assertIsDisplayed().fetchSemanticsNode()
        if (kotlin.math.abs(row.size.height - row.boundsInRoot.height) > 1f) {
            tell("CUT $it ${row.size.height} ${row.boundsInRoot}", rows.toList())
            val whole = runCatching { compose.waitUntil(2_000) { compose.onNodeWithContentDescription(it).fetchSemanticsNode().let { at -> kotlin.math.abs(at.size.height - at.boundsInRoot.height) <= 1f } } }.isSuccess
            tell("LATER whole $whole", rows.toList())
        }
        assertEquals("$it is not cut", row.size.height.toFloat(), row.boundsInRoot.height, 1f)
    }

    private fun tell(at: String, rows: List<String>) {
        fun bounds(node: SemanticsNodeInteraction) = runCatching { node.fetchSemanticsNode().let { "${it.size} ${it.boundsInRoot} at ${it.positionInRoot}" } }.getOrElse { "none" }
        val system = compose.runOnUiThread { androidx.core.view.ViewCompat.getRootWindowInsets(compose.activity.window.decorView) }
        val all = rows.map { "$it=" + bounds(compose.onNodeWithContentDescription(it)) } + listOf("words=" + bounds(compose.onNode(hasSetTextAction())),
            "send=" + bounds(compose.onNodeWithContentDescription("Send")), "add=" + bounds(compose.onNodeWithContentDescription("Add files")))
        android.util.Log.i("BoxProbe", "round $round ${now()}ms $at header $header all $all | bars $bars | system status ${system?.getInsets(androidx.core.view.WindowInsetsCompat.Type.statusBars())} " +
            "nav ${system?.getInsets(androidx.core.view.WindowInsetsCompat.Type.navigationBars())} ime ${system?.getInsets(androidx.core.view.WindowInsetsCompat.Type.ime())}")
        compose.onAllNodes(isRoot()).let { roots -> if (runCatching { roots.printToLog("BoxProbe") }.isFailure) android.util.Log.i("BoxProbe", "no tree") }
    }

    /** What is typed and the whole row of buttons show, all under the header. */
    private fun theBoxIsWhole() {
        val words = compose.onNode(hasSetTextAction()).assertIsDisplayed().getUnclippedBoundsInRoot()
        assertTrue("$words starts under the header, at $header", words.top >= header)
        for (button in listOf("Add files", "Send")) {
            val node = compose.onNodeWithContentDescription(button).assertIsDisplayed()
            val bounds = node.getUnclippedBoundsInRoot()
            assertEquals("$button is as tall as ever", BUTTON.value, bounds.height.value, 0.5f)
            assertTrue("$button lies under the words", bounds.top >= words.bottom)
            assertTrue("$button ends on the page", bounds.bottom <= header + UNDER_HEADER)
        }
        assertEquals("a whole box is not reported", 0, cutsReported())
    }

    /** How many cut boxes the page reported, a second from now. */
    private fun cutsReported(): Int {
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(1_100)
        return compose.runOnIdle { (Analytics.pending - reported).count { it.getValue("event").jsonPrimitive.content == AnalyticsEvent.MessageBoxCut.name } }
    }

    companion object {
        @JvmStatic @Parameterized.Parameters(name = "{0}") fun rounds(): List<Int> = (1..110).toList()
        /** What a 312 dp keyboard leaves under the header of a phone 640 dp high with a status bar of 52. */
        val UNDER_HEADER = 226.dp
        val BUTTON = 34.dp
        val LINES = (1..14).joinToString("\n") { "Line $it of what to check" }
        val COMMANDS = (1..12).map { AgentCommand("check-$it", "What it checks") }
        val MEMBERS = (1..8).map { Bot("member-$it", "Bot $it") }
        val THREAD = WorkTask("task-small", "Check the build", WorkStatus.Done, thread = "thread-small", talk = true, talkFiles = true,
            model = ThreadSetup.Model("gpt-5"))
        /** With the card in the chat that a message about it answers: without one there is no box. */
        val REPORT = Artifact("report-small", "small", "Weekly report", 1, entryId = "card-small")
        val WAITING = (1..6L).map {
            Entry("queued-$it", it, "small", rev = it, kind = "user", data = buildJsonObject { put("text", "Then check number $it"); put("status", "queued") })
        }
    }
}
