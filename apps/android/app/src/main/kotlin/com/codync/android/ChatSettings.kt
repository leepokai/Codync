package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.codync.android.design.CardSection

/** Settings › Chat: what this device's chats show, the working pill's thinking and steps and routines' run lines (iOS
 *  `ChatSettings`). */
@Composable
internal fun ChatSettings() {
    val details by ThinkingDetails.enabled.collectAsStateWithLifecycle()
    val routineRuns by RoutineRuns.enabled.collectAsStateWithLifecycle()
    CardSection("Chat", "Show thinking details lets you unfold a working bot's thinking and steps from its status in the chat. Turning off Show routine runs hides the line each routine run leaves in the chat; its reply and a failure that needs you still show. Only changes this device.") {
        row { SwitchRow("Show thinking details", isOn = details, onChange = ThinkingDetails::set) }
        row {
            SwitchRow("Show routine runs", isOn = routineRuns, onChange = { on ->
                RoutineRuns.set(on)
                Analytics.capture(AnalyticsEvent.RoutineRunsShown(on))
            })
        }
    }
}
