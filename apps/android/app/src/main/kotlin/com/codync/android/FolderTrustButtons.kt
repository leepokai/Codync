package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import com.codync.android.design.PrimaryButton
import com.codync.android.design.SecondaryButton
import com.codync.android.design.Space
import com.codync.android.design.Spinner

/** A folder trust card's answer while it waits (iOS `ConnectionRequestCard`): Trust or Not now, a spinner while it's sent. */
@Composable internal fun FolderTrustButtons(working: Boolean, enabled: Boolean, answer: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        PrimaryButton("Trust", enabled = enabled) { answer(true) }
        SecondaryButton("Not now", enabled = enabled) { answer(false) }
        if (working) Spinner()
    }
}

/** What a folder trust card says once answered; any other status reads as not trusted. */
internal fun folderTrustStatus(status: String) = if (status == "ready") "Trusted" else "Not trusted"
