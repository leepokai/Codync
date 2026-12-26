package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.codync.android.core.RoundState
import com.codync.android.design.*

/** How the answer of one of several stands, beside its name (iOS `AnswerMark`); nothing for one that wasn't asked, or that
 *  the user stopped. */
@Composable internal fun AnswerMark(state: RoundState?) {
    if (state == null || state == RoundState.Stopped) return
    val words = tr(state.label)
    Box(Modifier.semantics { contentDescription = words }) {
        when (state) {
            RoundState.Waiting -> ThinkingOrb(size = 13.dp, color = Palette.secondary)
            RoundState.Failed -> Symbol("exclamationmark.triangle.fill", size = 13.dp, tint = Palette.danger)
            RoundState.Passed -> Symbol("minus.circle", size = 11.dp, tint = Palette.tertiary)
            else -> Symbol("checkmark", size = 11.dp, tint = Palette.secondary)
        }
    }
}
