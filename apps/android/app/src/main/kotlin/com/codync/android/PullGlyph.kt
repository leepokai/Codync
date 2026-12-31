package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.PullRequest
import com.codync.android.core.PullState
import com.codync.android.design.*

/** A pull request state's glyph color: GitHub's, so the state reads at a glance; a draft is grey. */
private val PullState.tint: Color @Composable get() = when (this) {
    PullState.Open -> Palette.pullOpen
    PullState.Draft -> Palette.tertiary
    PullState.Merged -> Palette.pullMerged
    PullState.Closed -> Palette.pullClosed
}

/** Its glyph's `Symbol`: GitHub's Octicon for the state (MIT; `design`'s `pull_*` drawables, the same paths as iOS
 *  `PullIcons.xcassets` and the desktop's `pull-glyphs.ts`). */
private val PullState.glyph: String get() = when (this) {
    PullState.Open -> "pull.open"
    PullState.Draft -> "pull.draft"
    PullState.Merged -> "pull.merged"
    PullState.Closed -> "pull.closed"
}

/** A pull request's state, alone: its Octicon in the state's color (the desktop's `PullGlyph`). */
@Composable internal fun PullGlyph(pr: PullRequest, size: Dp) {
    Symbol(pr.state.glyph, size = size, tint = pr.state.tint)
}

/** In a Threads row, before its mark: the state's Octicon. A tap opens the pull request, not the thread; TalkBack
 *  reaches it through the row's menu (Open pull request). */
@Composable internal fun PullRowMark(pr: PullRequest) {
    val uri = LocalUriHandler.current
    // Only its tag (an id for UI tests) outside the clearing; the click inside it, hidden from TalkBack.
    Box(Modifier.semantics { testTagsAsResourceId = true }.testTag("thread-row-pr").clearAndSetSemantics {}
        .clip(RoundedCornerShape(Radius.xs)).clickable { uri.open(pr.url, OutboundLink.PullRequest) }
        .padding(Space.s4)) {
        PullGlyph(pr, 15.dp)
    }
}
