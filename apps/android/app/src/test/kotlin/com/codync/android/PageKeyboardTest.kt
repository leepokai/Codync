package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.core.ScreenControl
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode

/** The keyboard of a browser's page, and the address above it (`BrowserView`). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@ConscryptMode(ConscryptMode.Mode.OFF)
class PageKeyboardTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    @Test fun `the address keeps the focus when it hides the page keyboard`() {
        var keyboard by mutableStateOf(false)
        val control = ScreenControl {}
        compose.setContent {
            Column {
                BasicTextField("shop.example", {}, Modifier.testTag("address").onFocusChanged { if (it.isFocused) keyboard = false })
                Box(Modifier.size(200.dp)) { CanvasInput(control, keyboard) }
            }
        }
        compose.runOnIdle { keyboard = true }
        // Focused, not clicked: a click also draws the cursor's handle, whose popup needs the library resources unit tests have not.
        compose.onNodeWithTag("address").assertIsNotFocused().requestFocus()
        compose.onNodeWithTag("address").assertIsFocused()
        compose.runOnIdle { assertFalse(keyboard) }
    }
}
