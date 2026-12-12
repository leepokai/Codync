package com.codync.android

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import com.codync.android.core.Entry
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

/** A line from the computer whose own row was too large to decode: the stub's sentence, and the stored message on tap. */
class NoticeStubRenderTest {
    @get:Rule val compose = createComposeRule()

    @Test fun aStubNoticeShowsTheStoredSentenceAndNotItsId() {
        compose.setContent { Hosted { NoticeRow(stub(), addFallback = null, continuing = false) {} } }
        compose.onNodeWithText("Large message kept in storage (90000 characters).").assertIsDisplayed()
        compose.onNodeWithText(STORED_STUB_ID).assertDoesNotExist()
    }

    @Test fun aStubNoticeOpensItsStoredMessageWhenTapped() {
        var opened: String? = null
        compose.setContent {
            CompositionLocalProvider(LocalShowStoredMessage provides { entry -> opened = entry.id }) {
                Hosted { NoticeRow(stub(), addFallback = null, continuing = false) {} }
            }
        }
        compose.onNodeWithText("Large message kept in storage (90000 characters).").performClick()
        assertEquals("the stored row the sheet reads", "stub-notice", opened)
    }

    @Test fun aNoticeThatIsNotAStubKeepsItsOwnLineAndOpensNothing() {
        var opened: String? = null
        compose.setContent {
            CompositionLocalProvider(LocalShowStoredMessage provides { entry -> opened = entry.id }) {
                Hosted {
                    NoticeRow(Entry("plain", 1, "bot", rev = 1, kind = "notice", data = buildJsonObject {
                        put("text", "Routine finished.")
                    }), addFallback = null, continuing = false) {}
                }
            }
        }
        compose.onNodeWithText("Routine finished.").assertIsDisplayed().assertHasNoClickAction()
        assertEquals("a row that is not a stub opens nothing", null, opened)
    }

    private fun stub() = Entry("stub-notice", 1, "bot", rev = 1, kind = "notice", data = buildJsonObject {
        put("storedOnly", JsonPrimitive(true))
        put("text", STORED_STUB_ID)
        put("storedChars", 90_000)
    })
}
