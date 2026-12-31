package com.codync.android

import android.app.Application
import android.content.ComponentName
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.assertLeftPositionInRootIsEqualTo
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.codync.android.design.CodyncTheme
import com.codync.android.design.Text
import com.codync.android.design.Type
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.ConscryptMode
import org.robolectric.annotation.GraphicsMode

/** What a narrow phone's bar leaves of a thread's face and title (iOS `FacedTitleTests`). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [37], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@ConscryptMode(ConscryptMode.Mode.OFF)
class FacedTitleTest {
    /** The empty activity the content is shown in, which no manifest names. */
    @get:Rule(order = 0) val activity = object : ExternalResource() {
        override fun before() {
            val app = ApplicationProvider.getApplicationContext<Application>()
            shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        }
    }
    @get:Rule(order = 1) val compose = createComposeRule()

    /** [title] beside its face where the bar's buttons leave them [room]. */
    private fun show(title: String, room: Dp) = compose.setContent {
        CodyncTheme(false) {
            Box(Modifier.width(room)) {
                FacedTitle(Modifier, face = { Box(Modifier.size(22.dp).testTag("face")) }) {
                    Text(title, style = Type.footnote, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }

    @Test fun `a long title keeps its face where the buttons leave them room`() {
        show(LONG, 170.dp)
        compose.onNodeWithTag("face").assertIsDisplayed()
        compose.onNodeWithText(LONG).assertLeftPositionInRootIsEqualTo(30.dp)
    }

    @Test fun `the face gives a long title its place where they leave little`() {
        show(LONG, 100.dp)
        compose.onNodeWithTag("face").assertIsNotDisplayed()
        compose.onNodeWithText(LONG).assertLeftPositionInRootIsEqualTo(0.dp)
    }

    @Test fun `a title that fits beside its face keeps it`() {
        show("Fix it", 100.dp)
        compose.onNodeWithTag("face").assertIsDisplayed()
    }

    private companion object { const val LONG = "Rework the sync engine so offline edits merge" }
}
