package com.codync.android.screenshots

import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.isDebugInspectorInfoEnabled
import androidx.compose.ui.test.ComposeUiTestConfig
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import com.codync.android.AccountContext
import com.codync.android.LinkPage
import com.codync.android.openBot
import com.codync.android.openPage
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** How wide a tablet on its side is, in dp: the list stands beside the page. */
internal const val TABLET = 1280

/** Probe: animations run. */
internal var moves = false

/**
 * The pictures of the app's screens before and after a change (tools/ui-screenshots/android.mjs), one test a screen: it opens
 * the screen as a person gets there, on the made-up story, and draws it under its own name. A name is the desktop's where
 * both have the screen.
 */
@RunWith(StoryRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [37], instrumentedPackages = ["com.codync.android"])
abstract class Screens {
    @get:Rule val compose = createEmptyComposeRule(ComposeUiTestConfig(Still))
    @get:Rule val test = TestName()
    internal lateinit var app: StoryApp

    @Before fun open() {
        // Compose then says what its modifiers were given: the fill of a box, the size of an icon.
        isDebugInspectorInfoEnabled = MEASURES
        app = StoryApp(compose)
    }
    @After fun close() = app.close()

    /**
     * Draws what [open] leads to, and then [menu], on a phone [width] by [height] dp: taller than a real one where the page is longer.
     * [twist] is what each computer's story tells differently here.
     */
    internal fun screen(height: Int = 915, width: Int = 412, paired: Boolean = true, account: (AccountContext) -> AccountContext = { it },
        twist: StoryComputer.() -> Unit = {}, menu: (StoryApp.() -> Unit)? = null, open: StoryApp.() -> Unit = {}) {
        app.computers.forEach { it.twist() }
        app.start(width, height, paired, account)
        app.open()
        if (MEASURES) app.measure(test.methodName, menu) else app.picture(test.methodName, menu)
    }

    internal fun StoryApp.chat(bot: String) {
        requireNotNull(accounts.store(computers[0].id)).openBot(bot)
        settle()
    }

    internal fun StoryApp.page(page: LinkPage) {
        accounts.openPage(page)
        settle()
    }

    /** The bot list, beside the chat the app starts on. */
    internal fun StoryApp.openList() = tap("Bot list")

    /** Settings, a page of the Account sheet: Back leaves it, and then the sheet. */
    internal fun StoryApp.openSettings() {
        openList()
        tap("Account")
        tap("Settings")
    }

    /** [bot]'s details, which open on their first tab. */
    internal fun StoryApp.details(bot: String, tab: String? = null) {
        chat(bot.lowercase())
        tap("$bot, view details")
        tab?.let(::tap)
    }

    /** Probe: [moves] for a film. */
    private object Still : MotionDurationScale { override val scaleFactor get() = if (moves) 1f else 0f }

    private companion object {
        /** Whether the texts are measured (TextFit.kt) in place of the pictures: -PtextFit. */
        val MEASURES = !System.getProperty("codync.textFit").isNullOrEmpty()
    }
}
