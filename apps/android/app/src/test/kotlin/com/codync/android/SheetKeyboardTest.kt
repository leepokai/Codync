package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CodyncSheet
import com.codync.android.design.CodyncTheme
import com.codync.android.design.OverlayRoot
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** The keyboard as a sheet opens over the page being typed on: left up, it covers the sheet's lower half. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class SheetKeyboardTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    /** Opens a sheet with [content] over a page whose message is being typed. */
    private fun openOverMessage(content: @Composable () -> Unit) {
        var open by mutableStateOf(false)
        compose.setContent {
            CodyncTheme(false) {
                OverlayRoot {
                    Column {
                        // As the page's buttons do: a window whose field lets go of the focus gives it to the first that can take it.
                        Box(Modifier.size(1.dp).focusable())
                        BasicTextField("Hello", {}, Modifier.testTag("message"))
                    }
                    CodyncSheet(open, { open = false }, fitted = true, content = content)
                }
            }
        }
        compose.onNodeWithTag("message").requestFocus().assertIsFocused()
        compose.runOnIdle { open = true }
    }

    @Test fun `a sheet puts the page keyboard away`() {
        openOverMessage { Box(Modifier.size(200.dp).testTag("sheet")) }
        compose.onNodeWithTag("sheet").assertExists()
        compose.onNodeWithTag("message").assertIsNotFocused()
    }

    @Test fun `a field in the sheet that asks for the keyboard gets it`() {
        openOverMessage {
            val focus = remember { FocusRequester() }
            BasicTextField("", {}, Modifier.testTag("name").focusRequester(focus))
            LaunchedEffect(Unit) { focus.requestFocus() }
        }
        compose.onNodeWithTag("name").assertIsFocused()
    }
}
