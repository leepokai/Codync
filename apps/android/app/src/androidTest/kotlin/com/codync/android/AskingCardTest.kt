package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.width
import com.codync.android.core.Entry
import com.codync.android.core.WireJson
import kotlin.math.roundToInt
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/** The cards that ask in the chat read as one family (iOS `AskingCardTests`): a choice, an approval and another computer's
 *  request are equally wide. */
class AskingCardTest {
    @get:Rule val compose = createComposeRule()
    private var room by mutableStateOf(370.dp)
    private var textScale by mutableStateOf(1f)

    private fun entry(id: String, data: String) =
        Entry(id, 1, "bot", rev = 1, kind = "permission", data = WireJson.parseToJsonElement(data).jsonObject)

    private val choice = entry("choice", """{"decision": true, "status": "pending", "question": "Which way?", "choices": ["Left", "Right"]}""")
    private val approval = entry("approval",
        """{"status": "pending", "title": "npm test", "options": [{"optionId": "yes", "name": "Yes", "kind": "allow_once"}]}""")
    private val grant = entry("grant", """{"status": "pending", "title": "lead asks to use this computer", "actionKind": "remoteGrant",
        "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"}]}""")

    /** How wide each comes out, with what it leaves free at its far edge. */
    private fun widths() = listOf(choice, approval, grant).map { compose.onNodeWithTag(it.id).getUnclippedBoundsInRoot().width.value.roundToInt() }

    @Test fun theyTakeAPhonesWholeChatAndOnATabletEndAtOneWidthThatGrowsWithTheText() {
        compose.setContent {
            Hosted {
                CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, textScale)) {
                    Column(Modifier.requiredWidth(room)) {
                        Box(Modifier.testTag(choice.id)) { DecisionCard(choice, false, {}, {}, false, {}) }
                        Box(Modifier.testTag(approval.id)) { PermissionCard(approval, "Mac", false) {} }
                        Box(Modifier.testTag(grant.id)) { PermissionCard(grant, "Mac", false) {} }
                    }
                }
            }
        }
        assertEquals(listOf(370, 370, 370), widths())
        room = 1000.dp
        assertEquals(listOf(600, 600, 600), widths())
        textScale = 1.5f
        assertEquals(listOf(880, 880, 880), widths())
    }

    /** A value that wraps beside its name is no taller than its box, however wide the card. */
    @Test fun aRequestsArgumentsShowTheirLastLine() {
        val code = "const notes = await tools.demo.list({ folder: \"notes\" });\nawait tools.shell({ command: \"rm old-notes.txt\" });\nreturn notes;"
        val script = entry("script", """{"status": "pending", "title": "execute", "options": [], "arguments": {"code": ${JsonPrimitive(code)}}}""")
        compose.setContent { Hosted { Box(Modifier.requiredWidth(room)) { PermissionCard(script, "Mac", false) {} } } }
        for (width in listOf(300, 340, 370, 410)) {
            room = width.dp
            val value = compose.onNodeWithText(code)
            assertEquals("cut at $width dp", value.getUnclippedBoundsInRoot().bottom.value, value.getBoundsInRoot().bottom.value, 0.5f)
        }
    }
}
