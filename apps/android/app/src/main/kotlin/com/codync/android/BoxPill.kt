package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** The pills over a message box, side by side (iOS `BoxPillRow`); those that don't fit scroll sideways. */
@Composable internal fun BoxPillRow(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.scrollsAcross().padding(start = Space.s16, end = Space.s16, bottom = Space.s8),
        horizontalArrangement = Arrangement.spacedBy(Space.s8), content = content)
}

/** A glass pill that stands over a message box (iOS `BoxPill`): a mark and a word or two, which TalkBack hears as [label]. */
@Composable internal fun BoxPill(label: String, modifier: Modifier, action: () -> Unit, enabled: Boolean = true, content: @Composable RowScope.() -> Unit) {
    val (source, pressed) = rememberPress()
    // The tag and the click outside the clearing: both stay in its semantics.
    BoxPillLabel(modifier.clickable(source, null, enabled, onClick = action).clearAndSetSemantics { contentDescription = label; role = Role.Button }, pressed, enabled, content)
}

/** How such a pill looks, for one that opens a menu (iOS `BoxPillLabel`): what it shows is faint while it is off. */
@Composable internal fun BoxPillLabel(modifier: Modifier = Modifier, pressed: Boolean = false, enabled: Boolean = true, content: @Composable RowScope.() -> Unit) {
    Row(modifier.heightIn(min = 36.dp).glass(Capsule(), pressed = pressed).alpha(if (enabled) 1f else 0.4f).padding(horizontal = Space.s12),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6), content = content)
}
