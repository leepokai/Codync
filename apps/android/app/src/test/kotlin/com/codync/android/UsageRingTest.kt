package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.Density
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.PlanRing
import com.codync.android.design.CodyncTheme
import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode
import org.robolectric.annotation.GraphicsMode

/** The percent inside a thread's usage ring, 24 dp wide with a line of 2.4. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class UsageRingTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()
    private var percent by mutableStateOf(47)
    private var scale by mutableStateOf(1f)

    private fun show() = compose.setContent {
        CompositionLocalProvider(LocalDensity provides Density(DENSITY, scale)) {
            CodyncTheme(false) { UsageRing(PlanRing("seven_day", "Weekly", percent, PlanRing.Level.Low)) }
        }
    }

    /** The number as drawn with the reader's text at [size] times the default. */
    private fun number(of: Int, size: Float): TextLayoutResult {
        compose.runOnIdle { percent = of; scale = size }
        val layouts = mutableListOf<TextLayoutResult>()
        val text = compose.onNodeWithText("$of", useUnmergedTree = true).fetchSemanticsNode()
        compose.runOnIdle { text.config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts) }
        return layouts.single()
    }

    private val TextLayoutResult.letters get() = with(layoutInput.density) { layoutInput.style.fontSize.toPx() }

    @Test fun `the number stays inside the ring's line at every text size`() {
        show()
        for (of in listOf(7, 47, 100)) for (size in listOf(1f, 1.3f, 1.5f, 2f)) {
            val text = number(of, size)
            // Digits are about 0.73 of the letters' size high; the ring is widest at their middle.
            val corner = hypot(text.multiParagraph.getLineWidth(0) / 2, text.letters * 0.73f / 2)
            assertTrue("$of at ×$size reaches ${corner / DENSITY} dp from the middle", corner <= (24f / 2 - 2.4f) * DENSITY)
        }
    }

    @Test fun `the number grows with the reader's text while the ring has room`() {
        show()
        assertEquals(1.3f, number(47, 1.3f).letters / number(47, 1f).letters, 0.05f)
    }

    private companion object { const val DENSITY = 3f }
}
