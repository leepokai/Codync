package com.codync.android

import android.app.Application
import android.content.ComponentName
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import androidx.activity.ComponentActivity
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.children
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.ScreenControl
import com.codync.android.design.CodyncSheet
import com.codync.android.design.CodyncTheme
import com.codync.android.design.DialogAction
import com.codync.android.design.KeyboardGesture
import com.codync.android.design.LinkButton
import com.codync.android.design.OverlayRoot
import com.codync.android.design.PlainTextField
import com.codync.android.design.TextPrompt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** A drag down and a tap on empty ground while something is typed: the keyboard goes, and nothing else happens. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class KeyboardAwayTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createAndroidComposeRule<ComponentActivity>()

    private var open by mutableStateOf(true)
    private var name by mutableStateOf("Scout")
    private var presses by mutableIntStateOf(0)
    /** Whether the app sees a keyboard. */
    private var shown = false
    /** What was told of a keyboard that is still up. */
    private val stayed = mutableListOf<KeyboardGesture>()

    private val view get() = (compose.onRoot().fetchSemanticsNode().root as ViewRootForTest).view

    /** The keyboard comes up or goes, as a phone's does with the field that has the cursor; nothing draws in its place. */
    private fun keyboard(up: Boolean) {
        // Straight to the view: this window's own pass over its views doesn't come while nothing else moves.
        compose.runOnUiThread {
            ViewCompat.dispatchApplyWindowInsets(view, WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, if (up) 200 else 0))
                .setVisible(WindowInsetsCompat.Type.ime(), up).build())
        }
        compose.runOnIdle { assertEquals(up, shown) }
    }

    /** A sheet whose name is being typed, over a button, [more] and the empty rest of it. */
    private fun typeInSheet(more: @Composable () -> Unit = {}) = type {
        CodyncSheet(open, { open = false }) {
            Column(Modifier.fillMaxSize()) {
                NameField()
                LinkButton("Press", Modifier.testTag("button")) { presses++ }
                more()
                Box(Modifier.size(200.dp).testTag("ground"))
            }
        }
    }

    @Composable private fun NameField() =
        PlainTextField(name, { name = it }, Modifier.fillMaxWidth().testTag("name"), singleLine = true)

    /** The name on [page] is being typed. What is first takes the focus it lets go of: unlike a phone's, this window always hands it on. */
    @OptIn(ExperimentalLayoutApi::class)
    private fun type(page: @Composable () -> Unit) {
        compose.setContent {
            CodyncTheme(false) {
                OverlayRoot(stayed::add) {
                    val up = WindowInsets.isImeVisible
                    SideEffect { shown = up }
                    Box(Modifier.size(1.dp).focusable())
                    page()
                }
            }
        }
        compose.onNodeWithTag("name").requestFocus().assertIsFocused()
        keyboard(up = true)
    }

    @Test fun `a drag down puts the keyboard away and leaves the sheet where it is`() {
        typeInSheet()
        val before = compose.onNodeWithTag("name").getUnclippedBoundsInRoot()
        // Fast enough to throw a sheet shut.
        compose.onNodeWithTag("ground").performTouchInput { swipeDown(durationMillis = 80) }
        compose.onNodeWithTag("name").assertIsNotFocused()
        assertTrue(open)
        assertEquals(before, compose.onNodeWithTag("name").getUnclippedBoundsInRoot())
        keyboard(up = false)
        compose.onNodeWithTag("ground").performTouchInput { swipeDown(durationMillis = 80) }
        compose.runOnIdle { assertFalse("without the keyboard the same drag closes the sheet", open) }
    }

    @Test fun `a drag beside a dialog puts the keyboard away and leaves the dialog open`() {
        type { TextPrompt("Rename", open, { open = false }, field = { NameField() }) { listOf(DialogAction("Save") {}) } }
        fun beside(down: Float) = Offset(4f, 100 + down)
        compose.onRoot().performTouchInput { swipe(beside(0f), beside(80f)) }
        compose.onNodeWithTag("name").assertIsNotFocused()
        assertTrue(open)
        keyboard(up = false)
        compose.onRoot().performTouchInput { click(beside(0f)) }
        compose.runOnIdle { assertFalse("a tap there closes it", open) }
    }

    @Test fun `a tap on empty ground puts the keyboard away`() {
        typeInSheet()
        compose.onNodeWithTag("ground").performClick()
        compose.onNodeWithTag("name").assertIsNotFocused()
        assertTrue(open)
    }

    @Test fun `a tap on a tab's empty ground is not taken by the tabs hidden under it`() {
        type {
            TabLayer(true) { NameField() }
            TabLayer(false) {}
        }
        compose.onRoot().performTouchInput { click(Offset(4f, height - 4f)) }
        compose.onNodeWithTag("name").assertIsNotFocused()
    }

    @Test fun `a button is pressed by the first tap and leaves the keyboard up`() {
        typeInSheet()
        compose.onNodeWithTag("button").performClick()
        compose.onNodeWithTag("name").assertIsFocused()
        assertEquals(1, presses)
    }

    @Test fun `a list scrolls with the drag that puts the keyboard away`() {
        lateinit var scroll: ScrollState
        typeInSheet {
            scroll = rememberScrollState()
            Column(Modifier.fillMaxWidth().height(200.dp).verticalScroll(scroll).testTag("list")) {
                repeat(20) { Box(Modifier.size(60.dp).background(Color.Gray)) }
            }
        }
        compose.onNodeWithTag("list").performTouchInput { swipeUp() }
        compose.onNodeWithTag("name").assertIsFocused()
        val down = compose.runOnIdle { scroll.value }
        assertTrue(down > 0)
        compose.onNodeWithTag("list").performTouchInput { swipeDown() }
        compose.onNodeWithTag("name").assertIsNotFocused()
        assertTrue(compose.runOnIdle { scroll.value } < down)
        assertTrue(open)
    }

    @Test fun `a word half written stays as it is`() {
        typeInSheet()
        compose.runOnUiThread {
            val typed = requireNotNull(view.onCreateInputConnection(EditorInfo()))
            typed.setSelection(name.length, name.length)
            typed.setComposingText("ㄅㄛ", 1)
        }
        compose.onNodeWithTag("name").assertTextEquals("Scoutㄅㄛ")
        compose.onNodeWithTag("ground").performTouchInput { swipeDown() }
        compose.onNodeWithTag("name").assertIsNotFocused().assertTextEquals("Scoutㄅㄛ")
        assertEquals("Scoutㄅㄛ", name)
    }

    @Test fun `a drag in a text longer than its box scrolls that and leaves the keyboard up`() {
        var instructions by mutableStateOf((1..12).joinToString("\n") { "Step $it" })
        typeInSheet { PlainTextField(instructions, { instructions = it }, Modifier.fillMaxWidth().testTag("instructions"), maxLines = 4) }
        compose.onNodeWithTag("instructions").requestFocus()
        compose.onNodeWithTag("instructions").performTouchInput { swipeDown() }
        compose.onNodeWithTag("instructions").assertIsFocused()
        assertTrue(open)
        compose.runOnIdle { instructions = "Step 1" }
        // Or the next finger would be the second press of a double tap.
        compose.mainClock.advanceTimeBy(1_000)
        compose.onNodeWithTag("instructions").performTouchInput { swipeDown() }
        compose.onNodeWithTag("instructions").assertIsNotFocused()
        assertTrue(open)
    }

    @Test fun `a page's picture keeps the keyboard it is typed on with, not that of a question over it`() {
        type {
            Column {
                NameField()
                Box(Modifier.size(300.dp).testTag("page")) { CanvasInput(ScreenControl {}, keyboard = true) }
            }
        }
        compose.onNodeWithTag("page").performTouchInput { swipeDown() }
        compose.onNodeWithTag("name").assertIsNotFocused()
        val keys = requireNotNull(view.keyProxy())
        compose.runOnUiThread { keys.requestFocus() }
        compose.onNodeWithTag("page").performTouchInput { swipeDown() }
        compose.runOnIdle { assertTrue(keys.isFocused) }
    }

    private fun View.keyProxy(): KeyProxyField? =
        this as? KeyProxyField ?: (this as? ViewGroup)?.children?.firstNotNullOfOrNull { it.keyProxy() }

    /** The failure `keyboard_stayed` counts. */
    @Test fun `a keyboard still up a second later is told of, unless something was touched meanwhile`() {
        typeInSheet()
        compose.onNodeWithTag("ground").performTouchInput { swipeDown() }
        compose.onNodeWithTag("button").performClick()
        compose.mainClock.advanceTimeBy(1_100)
        compose.runOnIdle { assertEquals(emptyList<KeyboardGesture>(), stayed) }
        compose.onNodeWithTag("ground").performTouchInput { swipeDown() }
        compose.mainClock.advanceTimeBy(1_100)
        compose.runOnIdle { assertEquals(listOf(KeyboardGesture.Drag), stayed) }
    }
}
