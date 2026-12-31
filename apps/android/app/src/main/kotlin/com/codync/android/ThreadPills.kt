package com.codync.android

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BrowserState
import com.codync.android.core.PlanDoc
import com.codync.android.core.PullRequest
import com.codync.android.core.WorkTask
import com.codync.android.design.*
import com.kyant.shapes.Capsule

/** What a thread has open: its bot's browser, the pull request it is tied to and its plan. */
private data class ThreadPieces(val browser: BrowserState.Open?, val pull: PullRequest?, val plan: PlanDoc?)

/**
 * What [task]'s thread has open, side by side directly above its composer (iOS `ThreadPills`): [bot]'s browser, the pull
 * request it is tied to ([pr]) and its plan ([openPlan]). Those that don't fit scroll sideways; with none open, nothing.
 */
@Composable internal fun ThreadPills(bot: Bot, task: WorkTask, pr: PullRequest?, state: AppState, store: AppStore, openPlan: () -> Unit) {
    val thread = task.thread.orEmpty()
    var viewing by remember(thread) { mutableStateOf(false) }
    val uri = LocalUriHandler.current
    val pieces = ThreadPieces(state.openBrowser(thread), pr, task.planDoc)
    OverComposer(pieces.takeIf { it != ThreadPieces(null, null, null) }) { open ->
        BoxPillRow {
            open.browser?.let {
                val site = it.label(translator())
                BoxPill("${tr("Browser")} · $site", Modifier.testTag("browser-capsule"), { viewing = true }) {
                    Symbol("globe", size = 16.dp, tint = Palette.secondary)
                    Text(site, style = Type.subheadline, color = if (it.needsYou) Palette.attention else Palette.text, maxLines = 1)
                }
            }
            open.pull?.let {
                BoxPill(it.label(translator()), Modifier.testTag("thread-pr"), { uri.open(it.url, OutboundLink.PullRequest) }) {
                    PullGlyph(it, 16.dp)
                    Text("#${it.number}", style = Type.subheadline.monospacedDigit, color = Palette.text, maxLines = 1)
                }
            }
            open.plan?.let {
                val title = "${tr("Plan")} v${it.version}"
                BoxPill(title, Modifier.testTag("thread-plan"), openPlan) {
                    Symbol("doc.text", size = 16.dp, tint = Palette.secondary)
                    Text(title, style = Type.subheadline.monospacedDigit, color = Palette.text, maxLines = 1)
                }
            }
        }
    }
    BrowserSheet(thread, bot.name, viewing, store) { viewing = false }
}

/** The pills over a message box, side by side (iOS `BoxPillRow`); those that don't fit scroll sideways. */
@Composable internal fun BoxPillRow(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(start = Space.s16, end = Space.s16, bottom = Space.s8),
        horizontalArrangement = Arrangement.spacedBy(Space.s8), content = content)
}

/** A glass pill that stands over a message box (iOS `BoxPill`): a mark and a word or two, which TalkBack hears as [label]. */
@Composable internal fun BoxPill(label: String, modifier: Modifier, action: () -> Unit, content: @Composable RowScope.() -> Unit) {
    val (source, pressed) = rememberPress()
    // The tag and the click outside the clearing: both stay in its semantics.
    BoxPillLabel(modifier.clickable(source, null, onClick = action).clearAndSetSemantics { contentDescription = label; role = Role.Button }, pressed, content)
}

/** How such a pill looks, for one that opens a menu (iOS `BoxPillLabel`). */
@Composable internal fun BoxPillLabel(modifier: Modifier = Modifier, pressed: Boolean = false, content: @Composable RowScope.() -> Unit) {
    Row(modifier.heightIn(min = 36.dp).glass(Capsule(), pressed = pressed).padding(horizontal = Space.s12),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6), content = content)
}
