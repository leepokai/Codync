package com.codync.android.screenshots

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Looper
import android.provider.Settings
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalCursorBlinkEnabled
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performCustomAccessibilityActionWithLabel
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.center
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toOffset
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.work.testing.WorkManagerTestInitHelper
import coil3.ImageLoader
import coil3.serviceLoaderEnabled
import com.codync.android.AccountContext
import com.codync.android.AccountState
import com.codync.android.AccountStore
import com.codync.android.AppLanguageStore
import com.codync.android.CodyncApp
import com.codync.android.LocalNetworkImages
import com.codync.android.LocalStore
import com.codync.android.WidgetPreview
import com.codync.android.core.PlayedComputers
import com.codync.android.design.AppLanguage
import com.codync.android.design.CodyncTheme
import com.codync.android.design.LocalAppLanguage
import com.codync.android.design.LocalPhrases
import com.codync.android.design.LocalSystemTag
import com.codync.android.design.OverlayRoot
import java.io.File
import java.time.Duration
import java.util.TimeZone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.update
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

/** The real app on the story's computers: its root composable, stores, decoders and encrypted links. */
internal class StoryApp(private val compose: ComposeTestRule) : AutoCloseable {
    private val application = ApplicationProvider.getApplicationContext<Application>()
    val computers = Story.computers()
    private val played = PlayedComputers(computers.associateBy { it.hostName })
    private val main = shadowOf(Looper.getMainLooper())
    private var dark by mutableStateOf(false)
    private var look by mutableStateOf(LOOKS.first())
    lateinit var accounts: AccountStore
        private set
    private lateinit var scenario: ActivityScenario<ComponentActivity>
    private var beside: ActivityScenario<ComponentActivity>? = null
    /** How tall the keyboard is, in dp: 0 while it is away. */
    private var keyboard = 0

    /** Opens the app on a phone [width] by [height] dp, as [account] leaves it once it has loaded. */
    fun start(width: Int, height: Int, paired: Boolean, account: (AccountContext) -> AccountContext) {
        check(System.currentTimeMillis() == Story.now) { "The clock isn't stopped in Codync's code (StoryRunner)." }
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        RuntimeEnvironment.setQualifiers("en-rUS-w${width}dp-h${height}dp-normal-long-notround-notnight-420dpi-keyshidden-nonav")
        // Time moves only where settle() says so: left on, it would run with the wall clock during a wait.
        compose.mainClock.autoAdvance = false
        MemoryKeyStore.install()
        readyDecoder()
        shadowOf(application.packageManager).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true)
        WorkManagerTestInitHelper.initializeTestWorkManager(application)
        Settings.Global.putFloat(application.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        if (paired) LocalStore(application).run { saveComputers(computers.map { it.paired() }); completeSetup() }
        scenario = ActivityScenario.launch(ComponentActivity::class.java)
        scenario.onActivity { activity ->
            accounts = ViewModelProvider(activity, viewModelFactory { initializer { AccountStore(application) } })[AccountStore::class.java]
            activity.enableEdgeToEdge()
            phoneBars(activity.findViewById(android.R.id.content))
            // Without the loader's network part: a logo from the web shows as it does before it arrives.
            val images = ImageLoader.Builder(activity).serviceLoaderEnabled(false).coroutineContext(Dispatchers.Main).build()
            activity.setContent {
                val state by accounts.state.collectAsStateWithLifecycle()
                val states by accounts.computerStates.collectAsStateWithLifecycle()
                CompositionLocalProvider(LocalNetworkImages provides images, LocalCursorBlinkEnabled provides false) {
                    Looked { CodyncTheme(dark = dark) { OverlayRoot { CodyncApp(state, states, accounts) } } }
                }
            }
            accounts.setForeground(true)
        }
        settle()
        // Clerk isn't started here: what it would say comes from [account].
        accounts.mutableState.update { account(it.copy(account = AccountState(configured = true, ready = true), withoutAccount = paired)) }
        settle()
    }

    /** [content] as on a phone of another [look]: as many dp wide as that one says, in the same window. */
    @Composable private fun Looked(content: @Composable () -> Unit) {
        val context = LocalContext.current
        val configuration = LocalConfiguration.current
        val look = look
        val density = remember(look, configuration) {
            val phone = Configuration(configuration)
            phone.densityDpi = phone.densityDpi * WIDTH / look.width
            phone.fontScale = configuration.fontScale * look.scale
            Density(context.createConfigurationContext(phone))
        }
        val phrases = remember(look) { AppLanguageStore.phrases(context, look.language) }
        CompositionLocalProvider(LocalDensity provides density, LocalAppLanguage provides look.language, LocalSystemTag provides look.language.tag,
            LocalPhrases provides phrases, content = content)
    }

    /**
     * Robolectric's native code sets itself up the first time a picture is read from a file, and aborts the process when two
     * threads get there at once (`JniConstants: Class not found`), as a chat with two pictures does. So this thread goes first.
     */
    private fun readyDecoder() {
        val file = File.createTempFile("first", ".png", application.cacheDir)
        file.outputStream().use { Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)).recycle()
    }

    /** The status bar's and the gesture bar's room, which the system under the test leaves out, and the [keyboard]'s. */
    private fun phoneBars(content: View) {
        val density = content.resources.displayMetrics.density
        ViewCompat.setOnApplyWindowInsetsListener(content) { _, _ ->
            WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.statusBars(), Insets.of(0, (STATUS_BAR * density).toInt(), 0, 0))
                .setInsets(WindowInsetsCompat.Type.navigationBars(), Insets.of(0, 0, 0, (GESTURE_BAR * density).toInt()))
                .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, (keyboard * density).toInt()))
                .build()
        }
        ViewCompat.requestApplyInsets(content)
    }

    /** The keyboard comes up, as it does on a phone for the text field that has the cursor. Nothing draws in its place. */
    fun keyboard() {
        keyboard = KEYBOARD
        scenario.onActivity { ViewCompat.requestApplyInsets(it.findViewById(android.R.id.content)) }
        settle()
    }

    /**
     * Waits until everything the app asked for has arrived and shows. The app's own time (debounces, grace periods) stands
     * still while anything is under way and moves on in whole steps after it, so nothing depends on how fast this computer is.
     * An open page may ask the same again and again: only what wasn't asked before means there is more to come.
     */
    fun settle() {
        var known = asked()
        var steps = 0
        var left = MOST_STEPS
        while (steps < QUIET_STEPS) {
            check(left-- > 0) { "The app never stops asking the computer for something new: ${computers.flatMap { it.asked }.takeLast(QUIET_STEPS)}" }
            untilCalm()
            compose.mainClock.advanceTimeBy(STEP)
            main.idleFor(Duration.ofMillis(STEP))
            untilCalm()
            val now = asked()
            steps = if (now == known) steps + 1 else 0
            known = now
        }
    }

    private fun asked() = computers.sumOf { it.asked.size }

    /** Until the screen has drawn everything and nothing is under way that could change it. */
    private fun untilCalm() = compose.waitUntil(TIMEOUT) {
        // The app's work first, on its own: waitForIdle() would do it too, but gives up after a minute, which a busy computer can take.
        main.idle()
        compose.waitForIdle()
        // In this order: a task leaves what it has for the main thread before it is done.
        BackgroundWork.isDone() && main.isIdle
    }

    // What a person does, by the words on the screen (or what a screen reader calls them).

    fun tap(label: String) = act(label) { performClick() }
    fun hold(label: String) = act(label) { performTouchInput { longClick() } }

    /** Picks [action] of [label]'s own: a button inside it, which a screen reader offers under this name. */
    @OptIn(ExperimentalTestApi::class)
    fun choose(action: String, label: String) = act(label) { performCustomAccessibilityActionWithLabel(action) }

    /** Types [text] into the text field that says [into], or else the topmost one. */
    fun type(text: String, into: String? = null) {
        compose.onAllNodes(if (into == null) hasSetTextAction() else hasSetTextAction() and named(into)).onLast().performTextInput(text)
        settle()
    }

    fun back() {
        val page = beside
        if (page == null) scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
        else {
            page.close()
            beside = null
            scenario.moveToState(Lifecycle.State.RESUMED)
        }
        settle()
    }

    /** Scrolls [label] to the middle of its page, where no bar lies over it. */
    fun reach(label: String) {
        if (missing(label)) {
            // The list holds only the rows near what shows: from the first one on, until it has this one too.
            val list = compose.onAllNodes(hasScrollToIndexAction()).onLast()
            var row = 0
            while (missing(label)) {
                try { list.performScrollToIndex(row++) }
                catch (end: IllegalArgumentException) { throw AssertionError("No row of the $row here is called \"$label\". There is:\n${words()}", end) }
            }
            settle()
        }
        val page = scrolling(label).onLast()
        val by = middle(topmost(label)) - middle(page)
        val sideways = SemanticsProperties.HorizontalScrollAxisRange in page.fetchSemanticsNode().config
        page.performSemanticsAction(SemanticsActions.ScrollBy) { scroll ->
            check(if (sideways) scroll(by.x, 0f) else scroll(0f, by.y)) { "The page with \"$label\" doesn't scroll." }
        }
        settle()
    }

    private fun missing(label: String) = compose.onAllNodes(named(label)).fetchSemanticsNodes().isEmpty()

    /** What scrolls with [label] in it. */
    private fun scrolling(label: String) = compose.onAllNodes(hasScrollAction() and hasAnyDescendant(named(label)))

    /** Whether the row of tabs lies over [label], which its page scrolls clear of it. */
    private fun underTabs(label: String): Boolean {
        val tab = compose.onAllNodes(named("tab-more")).fetchSemanticsNodes().firstOrNull() ?: return false
        return middle(topmost(label)).y > tab.positionInRoot.y && scrolling(label).fetchSemanticsNodes().isNotEmpty()
    }

    private fun middle(node: SemanticsNodeInteraction) = node.fetchSemanticsNode().run { positionInRoot + size.center.toOffset() }

    /** The system's file picker, open now, answers with [file]. */
    fun pick(file: Uri) {
        scenario.onActivity { activity ->
            shadowOf(activity).run { receiveResult(nextStartedActivityForResult.intent, Activity.RESULT_OK, Intent().setData(file)) }
        }
        settle()
    }

    /** Opens a page Codync has beside the app, an activity of its own, until [back]. It follows the phone's theme. */
    fun beside(page: Intent) {
        RuntimeEnvironment.setQualifiers(if (dark) "+night" else "+notnight")
        scenario.moveToState(Lifecycle.State.CREATED)
        beside = ActivityScenario.launch<ComponentActivity>(page).onActivity { phoneBars(it.findViewById(android.R.id.content)) }
        settle()
    }

    /** Shows [content] in the app's place, as what Codync draws outside of its own pages. */
    fun show(content: @Composable (dark: Boolean) -> Unit) {
        scenario.onActivity { it.setContent { Looked { content(dark) } } }
        settle()
    }

    /** The computers go away, for longer than the app waits before it says so. */
    fun unplug() {
        played.unplug()
        repeat(OFFLINE_GRACE) { settle() }
    }

    /** Touches what is called [label]. A touch that changes nothing missed it, and the picture would be of another screen. */
    private fun act(label: String, touch: SemanticsNodeInteraction.() -> Unit) {
        // Longer words push it further down than where the pictures show it, or under the row of tabs.
        if (LongWords.areTold && (missing(label) || !topmost(label).isDisplayed() || underTabs(label))) reach(label)
        val before = said()
        val node = topmost(label).assertIsDisplayed()
        check(keyboard == 0 || middle(node).y < compose.onRoot().fetchSemanticsNode().size.height - with(compose.density) { keyboard.dp.toPx() }) {
            "\"$label\" is under the keyboard."
        }
        node.touch()
        settle()
        if (said() == before) throw AssertionError("Touching \"$label\" changed nothing. Is it further down (reach) or under something?")
    }

    /** [label] as it stands, or as the story's long words made it; or a test tag, for what shares its words with something else. */
    private fun named(label: String) = SemanticsMatcher("called \"$label\"") { node ->
        val texts = node.config.getOrNull(SemanticsProperties.Text).orEmpty() + listOfNotNull(node.config.getOrNull(SemanticsProperties.EditableText))
        texts.any { LongWords.without(it.text) == label } || node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { LongWords.without(it) == label } ||
            node.config.getOrNull(SemanticsProperties.TestTag) == label
    }

    /** The topmost of the nodes called [label]: a sheet lies over the same words. */
    private fun topmost(label: String): SemanticsNodeInteraction {
        if (missing(label)) throw AssertionError("Nothing here is called \"$label\". There is:\n${words()}")
        return compose.onAllNodes(named(label)).onLast()
    }

    /** What the screen says, for whoever writes the next step. */
    private fun words() = said().mapNotNull { it.words }.joinToString("\n")

    private fun said(): List<Said> = compose.onAllNodes(SemanticsMatcher("anything") { true }).fetchSemanticsNodes().map { node ->
        val text = node.config.getOrNull(SemanticsProperties.Text)?.joinToString(" ")
        val description = node.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ", "[", "]")
        Said(listOfNotNull(text, description).takeIf { it.isNotEmpty() }?.joinToString(" "), node.boundsInRoot,
            node.config.getOrNull(SemanticsProperties.Selected), node.config.getOrNull(SemanticsProperties.ToggleableState))
    }

    /** What a node of the screen says, where it is, and whether it is chosen or on. */
    private data class Said(val words: String?, val place: Rect, val selected: Boolean?, val on: ToggleableState?)

    /**
     * Draws what shows now in both themes. [menu] opens in each of them anew: the app doesn't repaint what lies behind an open
     * long-press menu when the theme changes.
     */
    fun picture(name: String, menu: (StoryApp.() -> Unit)?) {
        for (theme in listOf("light", "dark")) {
            dark = theme == "dark"
            settle()
            menu?.invoke(this)
            draw(File(theme, "$name.png"))
            if (menu != null) back()
        }
    }

    /** Probe: a picture of every frame while [begin] goes on and the keyboard moves to [to] dp, from frame [from] on, as Android's takes 285 ms. */
    fun film(name: String, to: Int, from: Int = 1, begin: () -> Unit = {}) {
        val before = keyboard
        begin()
        for (frame in 1..from + 28) {
            keyboard = before + (to - before) * (frame - from + 1).coerceIn(0, 17) / 17
            scenario.onActivity { ViewCompat.requestApplyInsets(it.findViewById(android.R.id.content)) }
            main.idle()
            compose.mainClock.advanceTimeByFrame()
            draw(File("light", "$name-%02d.png".format(frame)))
        }
        settle()
    }

    /** Probe: touches [label] without waiting for what comes of it. */
    fun press(label: String) { topmost(label).performClick() }

    private fun draw(file: File) {
        val image = compose.onRoot().captureToImage().asAndroidBitmap()
        File(OUT).resolve(file).apply { parentFile!!.mkdirs() }.outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** Measures the texts of what shows now, and of [menu], in every one of the [LOOKS]; one where a text doesn't fit is drawn. */
    fun measure(name: String, menu: (StoryApp.() -> Unit)?) {
        menu?.invoke(this)
        val problems = LOOKS.flatMap { next ->
            look = next
            settle()
            compose.textProblems(phrases(next)).map { "$next: $it" }.also { if (it.isNotEmpty()) draw(File("$name, $next.png")) }
        }
        look = LOOKS.first()
        settle()
        if (menu != null) back()
        if (problems.isNotEmpty()) throw AssertionError("Texts that don't fit (docs/guides/ui-screenshots.md):\n${problems.joinToString("\n")}")
    }

    /**
     * What the app itself says in [look], [counted], but for what the story or a sample calls someone, and for a plan
     * thread's one line under its title, which may end in "…".
     */
    private fun phrases(look: Look): Set<String> {
        val english = look.language == AppLanguage.En
        val names = Story.names + WidgetPreview.bots { it }.map { it.name }
        val phrases = AppLanguageStore.phrases(application, if (english) AppLanguage.Zh else look.language) - names - "Planning · read only"
        return (if (english) phrases.keys else phrases.values).mapTo(mutableSetOf(), ::counted)
    }

    /** Fails a screen that asked what the story can't answer, or that shows an error no computer was told to give. */
    override fun close() {
        val unanswered = computers.flatMap { it.unanswered }
        // Of computers that went away the app says so.
        val errors = if (!played.plugged) emptyList()
            else accounts.stores.value.mapNotNull { it.state.value.error } - computers.flatMap { it.refusals }.toSet()
        scenario.close()
        played.close()
        check(unanswered.isEmpty()) { "The story has no answer to $unanswered: add it to apps/desktop/src/renderer/demo/screens.ts" }
        check(errors.isEmpty()) { "The app shows an error: $errors" }
    }

    private companion object {
        /** Real time, only for a wait that never ends. */
        const val TIMEOUT = 120_000L
        /** One step of the app's time, and how many without a new question mean that no more will come. */
        const val STEP = 1_000L
        const val QUIET_STEPS = 3
        const val MOST_STEPS = 100
        const val OFFLINE_GRACE = 3
        /** A Pixel 7's bars, in dp. */
        const val STATUS_BAR = 52
        const val GESTURE_BAR = 24
        /** Gboard's height on it, the gesture bar's room included, in dp. */
        const val KEYBOARD = 312
        /** How wide the phone is that the pictures show, in dp. */
        const val WIDTH = 412
        val OUT: String = requireNotNull(System.getProperty("codync.uiScreenshots"))
    }
}
