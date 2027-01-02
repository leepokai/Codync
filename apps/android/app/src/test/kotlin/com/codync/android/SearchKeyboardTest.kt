package com.codync.android

import android.app.Application
import android.content.ComponentName
import android.text.InputType
import android.view.inputmethod.EditorInfo
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.input.ImeAction
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CodyncTheme
import com.codync.android.design.PlainTextField
import com.codync.android.design.plainKeyboard
import kotlinx.coroutines.awaitCancellation
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** What a field for a search, a name or a command asks of the keyboard. The text field alone: a search box's symbols are resources unit tests have not. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class SearchKeyboardTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    /** Gboard made "io.github…" into "so.github…", and the registry had no such connector. */
    @Test fun `the keyboard leaves what is searched for as typed`() =
        assertTypedAsIs { PlainTextField("", {}, singleLine = true, keyboard = plainKeyboard(ImeAction.Search)) }

    @Test fun `the keyboard leaves a connector's command as typed`() = assertTypedAsIs { PlainInput("", {}, "Command") }

    @OptIn(ExperimentalComposeUiApi::class)
    private fun assertTypedAsIs(field: @Composable () -> Unit) {
        var asked: EditorInfo? = null
        compose.setContent {
            InterceptPlatformTextInput({ request, _ ->
                asked = EditorInfo().also(request::createInputConnection)
                awaitCancellation()
            }) { CodyncTheme(false, content = field) }
        }
        compose.onNode(hasSetTextAction()).requestFocus()
        compose.waitUntil { asked != null }
        val changes = InputType.TYPE_TEXT_FLAG_AUTO_CORRECT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_CAP_WORDS
        // Without this flag Gboard corrects a field that asked for no corrections too.
        val keeps = InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        assertEquals(keeps, requireNotNull(asked).inputType and (changes or keeps))
    }
}
