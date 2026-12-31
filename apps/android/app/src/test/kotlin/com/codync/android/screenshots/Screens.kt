package com.codync.android.screenshots

import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.isDebugInspectorInfoEnabled
import androidx.compose.ui.test.ComposeUiTestConfig
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import com.codync.android.AccountContext
import com.codync.android.LinkPage
import com.codync.android.core.BotDestination
import com.codync.android.openPage
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestName
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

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
    private lateinit var app: StoryApp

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

    /** What [open] leads to, on phones of several widths and text sizes. */
    internal fun looks(looks: List<Look>, twist: StoryComputer.() -> Unit = {}, open: StoryApp.() -> Unit) {
        app.computers.forEach { it.twist() }
        app.start(412, 915, true) { it }
        app.open()
        app.pictures(test.methodName, looks)
    }

    internal fun StoryApp.chat(bot: String) {
        accounts.openBot(BotDestination("local", computers[0].id, bot))
        settle()
    }

    internal fun StoryApp.page(page: LinkPage) {
        accounts.openPage(page)
        settle()
    }

    /** [bot]'s details, which open on their first tab. */
    internal fun StoryApp.details(bot: String, tab: String? = null) {
        chat(bot.lowercase())
        tap("$bot, view details")
        tab?.let(::tap)
    }

    private object Still : MotionDurationScale { override val scaleFactor = 0f }

    private companion object {
        /** Whether the texts are measured (TextFit.kt) in place of the pictures: -PtextFit. */
        val MEASURES = !System.getProperty("codync.textFit").isNullOrEmpty()
    }
}
