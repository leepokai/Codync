package com.codync.android

import android.os.Build
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import com.codync.android.core.Computer
import com.codync.android.core.Pairing
import com.codync.android.design.ConfirmationDialog
import com.codync.android.design.DialogAction
import com.codync.android.design.NoticeDialog
import com.codync.android.design.Text
import com.codync.android.design.TextPrompt
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test

/**
 * The dialogs and the color panel as the sheet goes (`ScreenPresentationTest`): a tap on the card keeps it open, its words
 * are elements of their own for TalkBack (the card is no button that takes them in), and a tap on the dim closes it.
 */
class DialogTapsTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Before fun isolatedEmulatorOnly() { assumeTrue(Build.PRODUCT.startsWith("sdk")) }

    @Test fun aConfirmationKeepsATapOnItsCardAndItsWordsApart() = tapsStayOnTheCard("Delete Scout?") { closed ->
        ConfirmationDialog("Delete Scout?", true, closed, message = "Its chat goes too.") { listOf(DialogAction("Delete", destructive = true) {}) }
    }

    @Test fun aNoticeKeepsATapOnItsCardAndItsWordsApart() = tapsStayOnTheCard("Couldn't connect") { closed ->
        NoticeDialog("Couldn't connect", true, closed, message = "Check the computer is on.")
    }

    @Test fun aPairingLinkGetsOneAnswer() {
        val answers = mutableListOf<PairingLinkAnswer>()
        val asked = PairingLink("codync://pair", Pairing(Computer("id", "Office Mac", "key", urls = listOf("http://192.168.1.5:7433")), "code"))
        var link by mutableStateOf<PairingLink?>(asked)
        compose.setContent { Hosted { PairingLinkDialog(link) { answers += it; link = null } } }
        fun ask() { compose.runOnIdle { answers.clear(); link = asked }; compose.waitForIdle() }

        compose.onNodeWithText("Pair with Office Mac?").assertIsDisplayed()
        compose.onNodeWithText("192.168.1.5", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Pair").performClick()
        compose.runOnIdle { assertEquals("Pair doesn't answer Cancel first", listOf(PairingLinkAnswer.Pair), answers) }
        ask()
        compose.onNodeWithText("Cancel").performClick()
        compose.runOnIdle { assertEquals(listOf(PairingLinkAnswer.Cancel), answers) }
        ask()
        compose.onRoot().performTouchInput { click(topCenter + Offset(0f, 40f)) }
        compose.runOnIdle { assertEquals("a tap outside is Cancel", listOf(PairingLinkAnswer.Cancel), answers) }
    }

    @Test fun aTextPromptKeepsATapOnItsCardAndItsWordsApart() = tapsStayOnTheCard("Rename section") { closed ->
        TextPrompt("Rename section", true, closed, message = "Bots in it move too.", field = { Text("Field") }) { emptyList() }
    }

    @Test fun theColorPanelKeepsATapOnItsCardAndItsSwatchesApart() {
        var closed = 0
        compose.setContent { Hosted { SwatchPanel(true, selected = null, close = { closed++ }) {} } }
        val panel = compose.onNode(pane("Color")).assertIsDisplayed().assert(!hasClickAction())
        // Each swatch is its own choice, not part of one panel-wide button.
        assertEquals(true, compose.onAllNodes(hasClickAction() and hasAnyAncestor(pane("Color"))).fetchSemanticsNodes().size > 1)
        // In the card's top padding, clear of its rounded corners: a tap in a clipped-off corner is the dim's.
        panel.performTouchInput { click(topCenter + Offset(0f, 8f)) }
        compose.runOnIdle { assertEquals(0, closed) }
        compose.onRoot().performTouchInput { click(topCenter + Offset(0f, 40f)) }
        compose.runOnIdle { assertEquals(1, closed) }
    }

    /** Opens [dialog] titled [title]; a tap on its words leaves it open, and one on the dim above closes it once. */
    private fun tapsStayOnTheCard(title: String, dialog: @Composable (closed: () -> Unit) -> Unit) {
        var closed = 0
        compose.setContent { Hosted { dialog { closed++ } } }
        compose.onNode(pane(title)).assertIsDisplayed().assert(!hasClickAction())
        compose.onNode(hasText(title) and !hasClickAction()).assertIsDisplayed().performClick()
        compose.runOnIdle { assertEquals(0, closed) }
        compose.onRoot().performTouchInput { click(topCenter + Offset(0f, 40f)) }
        compose.runOnIdle { assertEquals(1, closed) }
    }

    private fun pane(title: String) = SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, title)
}
