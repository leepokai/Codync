package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.NotificationDot
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.fill
import com.codync.android.core.runStatusLabel
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** The mark at the start of a drawer's row. */
private val MARK = 34.dp

private val BotLineKind.color: Color @Composable get() = when (this) {
    BotLineKind.NeedsYou -> Palette.attention
    BotLineKind.Working, BotLineKind.Waiting -> Palette.secondary
    BotLineKind.Failed -> Palette.danger
}

/**
 * A row of the drawer (iOS `DrawerRow`): a [mark], a name with what belongs [beside] it, what goes on [now] under them, and a
 * dot. That and being the one [chosen], which has a ground, make the name heavier.
 */
@Composable private fun DrawerRow(name: String, dot: NotificationDot?, now: BotLine?, modifier: Modifier = Modifier, chosen: Boolean = false,
    beside: @Composable RowScope.() -> Unit = {}, mark: @Composable () -> Unit) {
    // Large text takes the lines it needs.
    val lines = if (largeText()) Int.MAX_VALUE else 1
    val ground = if (chosen) Modifier.background(Palette.fieldStrong, RoundedRectangle(Radius.m)) else Modifier
    Row(modifier.fillMaxWidth().then(ground).padding(horizontal = Space.s12, vertical = Space.s6), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        mark()
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Text(name, Modifier.weight(1f, fill = false), style = if (dot == null && !chosen) Type.body else Type.body.semibold, color = Palette.text,
                    maxLines = lines, overflow = TextOverflow.Ellipsis)
                beside()
            }
            if (now != null) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                if (now.kind == BotLineKind.Working) ThinkingOrb(size = 13.dp, color = Palette.secondary)
                Text(now.text, style = Type.footnote, color = now.kind.color, maxLines = lines, overflow = TextOverflow.Ellipsis)
            }
        }
        dot?.let { NotificationDotView(it) }
    }
}

/** A row whose computer is out of reach is faint: what it says was last known before (iOS `faint`). */
private fun Modifier.faint(state: AppState) = if (state.unreachable) graphicsLayer { alpha = 0.45f } else this

/** One bot, its avatar with [face]; the one [chosen] has the chat beside the list. Under its name stands only what goes on now: that chat has
 *  the rest (iOS `BotRow`). */
@Composable internal fun BotRow(bot: Bot, state: AppState, face: RosterFace = RosterFace.Character, chosen: Boolean = false) {
    val away = bot.ownedBy?.takeIf { it.reach == "away" }
    val now = if (away == null) botLine(bot, translator()) else BotLine(BotLineKind.Waiting, fill(tr("{computer} is away"), "computer" to away.computer))
    DrawerRow(bot.name, bot.dot, now, Modifier.faint(state), chosen, beside = {
        bot.ownedBy?.let { OnComputer(it) }
        if (state.screen?.agentBot == bot.id) Symbol("cursorarrow.motionlines", size = 14.dp, tint = Palette.accent, contentDescription = tr("Using the computer"))
    }) { AvatarWithStatus(bot, state.bots, MARK, face) }
}

/** A pinned workflow in the bot list, and how its run stands while there is one (iOS `PinnedWorkflowRow`). */
@Composable internal fun PinnedWorkflowRow(workflow: WorkflowSummary, state: AppState) {
    val now = workflow.running?.let { BotLine(if (workflow.needsYou) BotLineKind.NeedsYou else BotLineKind.Waiting, tr(runStatusLabel(it))) }
    DrawerRow(workflow.title.ifBlank { tr("Workflow") }, NotificationDot.NeedsYou.takeIf { workflow.needsYou }, now, Modifier.faint(state)) {
        Box(Modifier.size(MARK).background(Palette.field, RoundedRectangle(Radius.tile(MARK))), contentAlignment = Alignment.Center) {
            Symbol("workflow", size = 19.dp, tint = Palette.text)
        }
    }
}
