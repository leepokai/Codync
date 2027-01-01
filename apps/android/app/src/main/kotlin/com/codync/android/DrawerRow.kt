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
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.NotificationDot
import com.codync.android.core.WorkflowSummary
import com.codync.android.core.fill
import com.codync.android.core.folderName
import com.codync.android.core.memberCount
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** The mark at the start of a drawer's row. */
private val MARK = 34.dp

private val BotLineKind.color: Color @Composable get() = when (this) {
    BotLineKind.NeedsYou -> Palette.attention
    BotLineKind.Working, BotLineKind.Waiting -> Palette.secondary
    BotLineKind.Failed -> Palette.danger
}

/** The lines a row's words may take: one, or at large text those they need. */
private val rowLines: Int @Composable get() = if (largeText()) Int.MAX_VALUE else 1

/**
 * A row of the drawer (iOS `DrawerRow`): a [mark], a name with what belongs [beside] it, what there is to know [now] under them,
 * and a dot. That and being the one [chosen], which has a ground, make the name heavier. One that [opensPage] over the list has an
 * arrow at its end.
 */
@Composable private fun DrawerRow(name: String, dot: NotificationDot?, now: @Composable () -> Unit, modifier: Modifier = Modifier, chosen: Boolean = false,
    pinned: Boolean = false, opensPage: Boolean = false, beside: @Composable RowScope.() -> Unit = {}, mark: @Composable () -> Unit) {
    val ground = if (chosen) Modifier.background(Palette.fieldStrong, RoundedRectangle(Radius.m)) else Modifier
    Row(modifier.fillMaxWidth().then(ground).padding(horizontal = Space.s12, vertical = Space.s6), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        mark()
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                if (pinned) Symbol("pin.fill", size = 13.dp, tint = Palette.tertiary)
                Text(name, Modifier.weight(1f, fill = false), style = if (dot == null && !chosen) Type.body else Type.body.semibold, color = Palette.text,
                    maxLines = rowLines, overflow = TextOverflow.Ellipsis)
                beside()
            }
            now()
        }
        dot?.let { NotificationDotView(it) }
        if (opensPage) Symbol("chevron.right", size = 14.dp, tint = Palette.tertiary)
    }
}

/** What goes on with a bot: the moving mark of it, and its words. */
@Composable private fun NowLine(line: BotLine) = Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
    when (line.kind) {
        BotLineKind.NeedsYou -> ThinkingOrb(ThinkingOrbState.Listening, 16.dp, Palette.warning)
        BotLineKind.Working -> ThinkingOrb(size = 13.dp, color = Palette.secondary)
        BotLineKind.Waiting, BotLineKind.Failed -> Unit
    }
    Text(line.text, style = Type.footnote, color = line.kind.color, maxLines = rowLines, overflow = TextOverflow.Ellipsis)
}

/** A row whose computer is out of reach is faint: what it says was last known before (iOS `faint`). */
private fun Modifier.faint(state: AppState) = if (state.unreachable) graphicsLayer { alpha = 0.45f } else this

/** One bot, its avatar with [face]; the one [chosen] has the chat beside the list. Under its name stands what goes on now, or what it is
 *  before its first message: that chat has the rest (iOS `BotRow`). */
@Composable internal fun BotRow(bot: Bot, state: AppState, face: RosterFace = RosterFace.Character, chosen: Boolean = false) {
    val away = bot.ownedBy?.takeIf { it.reach == "away" }
    val now = if (away != null) BotLine(BotLineKind.Waiting, fill(tr("{computer} is away"), "computer" to away.computer))
        else botLine(bot, translator()) ?: BotLine(BotLineKind.Waiting, introduction(bot, state)).takeIf { bot.lastMessage == null }
    DrawerRow(bot.name, bot.dot, { now?.let { NowLine(it) } }, Modifier.faint(state), chosen, pinned = bot.pinned, beside = {
        bot.ownedBy?.let { OnComputer(it) }
        if (state.screen?.agentBot == bot.id) Symbol("cursorarrow.motionlines", size = 14.dp, tint = Palette.accent, contentDescription = tr("Using the computer"))
    }) { AvatarWithStatus(bot, state.bots, MARK, face) }
}

/** What a bot is before its first message: its agent and folder, or how many bots a group has. */
@Composable private fun introduction(bot: Bot, state: AppState): String =
    if (bot.kind == "group") fill(tr("{count} bots"), "count" to "${bot.memberCount}")
    else "${backendName(state, bot.backend)} · ${bot.folderName ?: tr("Own folder")}"

/** A pinned workflow in the bot list: where it runs, its id and how its last run went (iOS `PinnedWorkflowRow`). */
@Composable internal fun PinnedWorkflowRow(workflow: WorkflowSummary, state: AppState) {
    DrawerRow(workflow.title.ifBlank { tr("Workflow") }, NotificationDot.NeedsYou.takeIf { workflow.needsYou }, {
        val place = workflow.location?.let { it.project ?: tr("This computer") }
        val id = Type.footnote.monospaced.toSpanStyle().copy(color = Palette.tertiary)
        // Cut in the middle: the id tells two of the same name apart.
        Text(buildAnnotatedString {
            place?.let { append("$it · ") }
            withStyle(id) { append(workflow.id.take(8)) }
        }, style = Type.footnote, color = Palette.secondary, maxLines = rowLines, overflow = TextOverflow.MiddleEllipsis)
        // The dot says it already while it needs the user: TalkBack reads it once.
        Box(if (workflow.needsYou) Modifier.clearAndSetSemantics {} else Modifier) { WorkflowOutcome(workflow, rowLines) }
    }, Modifier.faint(state), opensPage = true) {
        Box(Modifier.size(MARK).background(Palette.field, RoundedRectangle(Radius.tile(MARK))), contentAlignment = Alignment.Center) {
            Symbol("workflow", size = 19.dp, tint = Palette.text)
        }
    }
}
