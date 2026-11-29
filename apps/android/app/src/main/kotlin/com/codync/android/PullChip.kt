package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import com.codync.android.core.PullChecks
import com.codync.android.core.PullRequest
import com.codync.android.core.PullState
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/**
 * The pull request a thread is tied to, in its header beside Details (iOS `PullChip`, the desktop's): its state's
 * symbol, its number and its checks' mark (failing in red), on glass; its state and review are in its label. A tap
 * opens it in the browser.
 */
@Composable internal fun PullChip(pr: PullRequest, modifier: Modifier = Modifier) {
    val uri = LocalUriHandler.current
    val (source, pressed) = rememberPress()
    val label = pr.label(translator())
    Row(modifier.heightIn(min = 44.dp).glass(Capsule(), pressed = pressed)
        .clickable(source, null) { uri.open(pr.url, OutboundLink.PullRequest) }
        .clearAndSetSemantics { contentDescription = label; role = Role.Button }
        .testTag("thread-pr")
        .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Symbol(pr.state.symbol, size = 15.dp, tint = if (pr.state == PullState.Draft) Palette.tertiary else Palette.secondary)
        Text("#${pr.number}", style = Type.subheadline.semibold, color = Palette.text, maxLines = 1)
        pr.checks?.let { Symbol(it.symbol, size = 12.dp, tint = if (it == PullChecks.Failing) Palette.danger else Palette.tertiary) }
    }
}
