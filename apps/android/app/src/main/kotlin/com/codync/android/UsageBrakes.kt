package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import com.codync.android.core.BRAKE_PERCENTS
import com.codync.android.core.BRAKE_STEP
import com.codync.android.core.BotDraft
import com.codync.android.design.*

/**
 * A bot's Usage limits section: its usage brakes, each off by default, with the usage percent it starts at
 * (docs/features/usage-limits.md#usage-brakes). Only the brakes the host has (its bots say).
 */
@Composable internal fun UsageBrakes(draft: BotDraft, change: (BotDraft) -> Unit) {
    if (draft.slowNearLimit == null && draft.pauseNearLimit == null) return
    CardSection("Usage limits", fold = "bot.usage") {
        brakeRow("brake-slow", "Slow down near usage limit", "Near the agent's usage limit, run one thread at a time. Off: up to Threads at once.",
            draft.slowNearLimit, draft.slowNearLimitPercent, { change(draft.copy(slowNearLimit = it)) }) { change(draft.copy(slowNearLimitPercent = it)) }
        brakeRow("brake-pause", "Pause bot-to-bot work near usage limit",
            "Near an agent's usage limit, work bots hand each other without you pauses until you press Continue.",
            draft.pauseNearLimit, draft.pauseNearLimitPercent, { change(draft.copy(pauseNearLimit = it)) }) { change(draft.copy(pauseNearLimitPercent = it)) }
    }
}

/**
 * One brake: its switch, and while it's on, the percent it starts at unfolding under it (one setting: no line inside).
 * [tag] names its Starts at row, so a test reaches that row's stepper, not Threads at once's (iOS `UsageBrakes`).
 */
private fun CardRows.brakeRow(tag: String, title: String, detail: String, on: Boolean?, percent: Int?, setOn: (Boolean) -> Unit, setPercent: (Int) -> Unit) {
    on ?: return
    row {
        Column {
            SwitchRow(title, detail, on, setOn)
            if (percent != null) AnimatedVisibility(on, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                ValueRow("Starts at", Modifier.padding(top = 16.dp).semantics { testTagsAsResourceId = true }.testTag(tag)) {
                    Stepper(percent / BRAKE_STEP, BRAKE_PERCENTS.first / BRAKE_STEP..BRAKE_PERCENTS.last / BRAKE_STEP,
                        { setPercent(it * BRAKE_STEP) }, label = { "${it * BRAKE_STEP}%" })
                }
            }
        }
    }
}
