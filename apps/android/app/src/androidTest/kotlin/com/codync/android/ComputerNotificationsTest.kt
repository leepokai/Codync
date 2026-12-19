package com.codync.android

import android.content.Context
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assume.assumeFalse
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import com.codync.android.core.NotificationLevel
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

class ComputerNotificationsTest {
    @get:Rule val compose = createComposeRule()

    @Test fun missingPermissionOpensPermissionWithoutChangingComputerPreference() {
        var opened = false
        var saved = NotificationLevel.All
        compose.setContent { Hosted {
            ComputerNotificationsControl(saved, true, false, { saved = it }, { opened = true })
        } }
        compose.onAllNodes(isToggleable()).assertCountEquals(0)
        compose.onNodeWithText("Turn on notifications in Settings").performClick()
        assertTrue(opened)
        assertEquals(NotificationLevel.All, saved)
    }

    @Test fun settingsRemembersPermissionDeniedFromAnotherEntryPoint() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        assumeFalse(notificationsAllowed(context))
        val prefs = context.getSharedPreferences("codync-push", Context.MODE_PRIVATE)
        val previous = PushPreferences.asked(context)
        try {
            // The computer row and onboarding persist the same denial marker.
            PushPreferences.markAsked(context)
            compose.setContent { Hosted { NotificationsSection() } }
            compose.onNodeWithText("Off in Settings").assertIsDisplayed()
            compose.onNodeWithText("Turn on").assertDoesNotExist()
        } finally {
            prefs.edit().putBoolean("asked", previous).commit()
        }
    }

    @Test fun permissionChangesRestoreTheSavedPreferenceAndKeepTheSwitchEditable() {
        var allowed by mutableStateOf(false)
        var saved by mutableStateOf(NotificationLevel.Off)
        compose.setContent { Hosted {
            ComputerNotificationsControl(saved, false, allowed, { saved = it }, {})
        } }
        compose.runOnIdle { allowed = true }
        compose.onNode(isToggleable()).assertIsOff().performClick().assertIsOn()
        compose.runOnIdle { allowed = false }
        compose.onAllNodes(isToggleable()).assertCountEquals(0)
        assertEquals(NotificationLevel.All, saved)
        compose.runOnIdle { allowed = true }
        compose.onNode(isToggleable()).assertIsOn()
    }

    @Test fun aPickedLevelKeepsItsMenuWhileTheComputerIsAway() {
        compose.setContent { Hosted {
            ComputerNotificationsControl(NotificationLevel.Needed, null, true, {}, {})
        } }
        compose.onAllNodes(isToggleable()).assertCountEquals(0)
        compose.onNodeWithText(NotificationLevel.Needed.summary).assertIsDisplayed()
    }

    @Test fun aConnectedComputerWithoutLevelsKeepsTheSwitchForTheImportantDefault() {
        compose.setContent { Hosted {
            ComputerNotificationsControl(NotificationLevel.Important, false, true, {}, {})
        } }
        compose.onNode(isToggleable()).assertIsOn()
        compose.onNodeWithText(NotificationLevel.Important.summary).assertDoesNotExist()
    }

    @Test fun aHostWithLevelsOffersTheFourAndSaysWhatThePickedOneDoes() {
        var saved by mutableStateOf(NotificationLevel.All)
        compose.setContent { Hosted {
            ComputerNotificationsControl(saved, true, true, { saved = it }, {})
        } }
        compose.onAllNodes(isToggleable()).assertCountEquals(0)
        compose.onNodeWithText("Every reply and report").assertIsDisplayed()
        compose.onNodeWithContentDescription("Push notifications").performClick()
        compose.onNodeWithText("Only when needed").performClick()
        compose.onNodeWithText(NotificationLevel.Needed.summary).assertIsDisplayed()
        assertEquals(NotificationLevel.Needed, saved)
    }
}
