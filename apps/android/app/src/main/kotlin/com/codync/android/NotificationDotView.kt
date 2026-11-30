package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.NotificationDot
import com.codync.android.core.ThreadMark
import com.codync.android.core.WorkStatus
import com.codync.android.design.Palette
import com.codync.android.design.tr

/** A [NotificationDot]'s colour: the ink (unread), amber (needs you) or the failed coral. */
internal val NotificationDot.color: Color @Composable get() = when (this) {
    NotificationDot.NeedsYou -> Palette.warning
    NotificationDot.Failed -> Palette.dotFailed
    NotificationDot.Unread -> Palette.accentFill
}

/**
 * A [NotificationDot] as every list draws it (iOS `NotificationDotView`): a filled circle, the same size for all three.
 * TalkBack says what it means; UI tests find it by `dot-<kind>`.
 */
@Composable internal fun NotificationDotView(dot: NotificationDot, modifier: Modifier = Modifier, size: Dp = 10.dp, dimmed: Boolean = false,
    label: String? = null) {
    // [label]: what TalkBack says instead of the dot's meaning (a thread row's mark says its status); [dimmed]: a
    // failure already seen keeps its coral mark, faint.
    val said = tr(label ?: dot.label)
    Box(modifier.size(size).alpha(if (dimmed) 0.45f else 1f).background(dot.color, CircleShape)
        .semantics { contentDescription = said; testTagsAsResourceId = true }.testTag(dot.accessibilityId))
}

/**
 * A thread row's one mark at its end ([ThreadMark], iOS `ThreadMarkView`): its dot while the user hasn't seen a thread
 * they started, the coral dot (dimmed once seen) for one that failed or was stopped, the amber dot while it needs the
 * user, else its plain status mark. The same dots as the desktop's `ThreadStatusMark`.
 */
@Composable internal fun ThreadMarkView(mark: ThreadMark) {
    Box(Modifier.size(16.dp), contentAlignment = Alignment.Center) {
        when (mark) {
            is ThreadMark.Dot -> NotificationDotView(mark.dot)
            is ThreadMark.SeenFailure -> NotificationDotView(NotificationDot.Failed, dimmed = true, label = mark.status.title)
            is ThreadMark.Status ->
                if (mark.status == WorkStatus.NeedsYou) NotificationDotView(NotificationDot.NeedsYou) else WorkMark(mark.status)
        }
    }
}
