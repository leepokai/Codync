package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** A list above the box: hugs its rows, scrolls past 280 dp (iOS `ComposerList`), on a small phone past the first [least] of them. */
@Composable private fun ComposerList(modifier: Modifier, least: Int = 2, rows: @Composable () -> Unit) {
    Box(modifier.fillMaxWidth().heightIn(max = 280.dp).glass(RoundedRectangle(Radius.xl)).verticalScroll(rememberScrollState())
        .padding(vertical = Space.s6)) { RowsToScroll(least, rows) }
}

/** A row of a list above the box: its icon, name and what it is, beside it where it has room for a few words, else under
 *  it, each on one line; the app's [own] words show whole. Tapping it picks it (iOS `ComposerListRow`). */
@Composable private fun ComposerListRow(title: String, detail: String, pick: () -> Unit, own: Boolean = false, icon: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().plainButton(action = pick)
        .semantics(mergeDescendants = true) { contentDescription = title }.padding(horizontal = Space.s14, vertical = Space.s10),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Box(Modifier.width(20.dp), contentAlignment = Alignment.Center) { icon() }
        val lines = if (own) Int.MAX_VALUE else 1
        // As wide as its words: by their longest word alone a FlowRow takes what it puts under the name to fit beside it, and says too small
        // a least height, which [RowsToScroll] goes by.
        val whole = Modifier.width(IntrinsicSize.Max)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s10), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(title, whole, style = Type.subheadline, color = Palette.text, maxLines = lines)
            if (detail.isNotEmpty()) Text(detail, if (own) whole else Modifier.weight(1f).widthIn(min = Type.subheadline.ems(8)),
                style = Type.subheadline, color = Palette.secondary, maxLines = lines)
        }
    }
}

/**
 * The `/` list: each command's icon (the symbol of where it comes from, as its capsule), name and what it does; tapping one runs it
 * (iOS `CommandList`). While any of the agent's own commands is listed, headings set Codync's (built-in commands, skills) apart from
 * the agent's.
 */
@Composable internal fun CommandList(commands: List<SlashCommand>, agentName: (String) -> String, agentRegistry: (String) -> String,
    pick: (SlashCommand) -> Unit, modifier: Modifier = Modifier) {
    val groups = SlashCommands.groups(commands)
    val headed = groups.size > 1 || groups.any { (agent, _) -> agent != null }
    val translate = translator()
    ComposerList(modifier, least = if (headed) 3 else 2) {
        for ((agent, rows) in groups) {
            if (headed) Text(agent?.let(agentName) ?: "Codync",
                Modifier.fillMaxWidth().semantics { heading() }.padding(start = Space.s14, end = Space.s14, top = Space.s8, bottom = Space.s2),
                style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            for (command in rows) ComposerListRow(command.shownTitle(translate), command.shownDetail(translate), { pick(command) }, own = command.isOwn) {
                CommandIcon(command, agentRegistry, 17.dp, Palette.secondary)
            }
        }
    }
}

/** The `@` list in a group: each member's face, name and description, or its address on another computer; tapping one mentions it (iOS `MentionList`). */
@Composable internal fun MentionList(members: List<Bot>, bots: List<Bot>, mention: (Bot) -> Unit, modifier: Modifier = Modifier) {
    ComposerList(modifier) {
        for (member in members) ComposerListRow(member.name, member.description.ifEmpty { member.id.takeIf { '@' in it }.orEmpty() }, { mention(member) }) {
            BotAvatar(member, bots, 18.dp)
        }
    }
}
