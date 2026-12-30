package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CodyncTheme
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
import org.robolectric.annotation.GraphicsMode

/** The name on a group's page: whole however long, and one line of text whatever is typed or pasted (iOS `GroupEditorTests`). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class GroupNameFieldTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()
    private var name by mutableStateOf("")
    private val field get() = compose.onNode(hasSetTextAction())

    private fun show(initial: String) {
        name = initial
        compose.setContent {
            CodyncTheme(false) {
                Column(Modifier.width(320.dp)) {
                    // As the page's buttons do: a window whose field lets go of the focus gives it to the first that can take it.
                    Box(Modifier.size(1.dp).focusable())
                    GroupNameField(name, "Name") { name = it }
                }
            }
        }
        field.requestFocus().performTextInputSelection(TextRange(initial.length))
    }

    @Test fun `a long name is read whole`() {
        show("Release coordination for both phones and the desktop: versions, notes, screenshots and who answers what")
        val layouts = mutableListOf<TextLayoutResult>()
        compose.runOnIdle { field.fetchSemanticsNode().config[SemanticsActions.GetTextLayoutResult].action?.invoke(layouts) }
        assertTrue("it takes several lines", layouts.single().lineCount > 2)
        assertFalse(layouts.single().hasVisualOverflow)
    }

    @Test fun `a Return typed in the name ends the typing`() {
        show("Sprint planning")
        field.assertIsFocused().performTextInput("\n")
        field.assertIsNotFocused()
        assertEquals("Sprint planning", name)
    }

    @Test fun `a name pasted with line breaks stays on one line`() {
        show("Sprint")
        field.performTextInput(" planning\nfor May")
        field.assertIsFocused()
        assertEquals("Sprint planning for May", name)
    }
}
