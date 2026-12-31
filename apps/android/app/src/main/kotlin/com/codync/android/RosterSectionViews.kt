package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.design.*

/**
 * A section's heading, drawn like iOS `ComputerSection`: its name and bot count, the highest dot of
 * their chats while folded, and the chevron. Tap folds it; touch and hold opens [actions] (none for a host without sections).
 */
@Composable internal fun SectionHeader(header: RosterLine.Header, toggle: () -> Unit, actions: List<MenuItem>, modifier: Modifier = Modifier, drag: ContextDrag? = null, move: (Int) -> Unit = {}) {
    val translate = translator()
    val turn by animateFloatAsState(if (header.folded) -90f else 0f, Motion.layout(), label = "Chevron")
    val state = if (header.folded) tr("Collapsed") else tr("Expanded")
    // The dot it shows: only while its rows, which show their own, are folded away.
    val dot = header.dot.takeIf { header.folded }
    // "Work, 2 bots, Unread", its phrase translated before the name goes in: last, so one that reads "{count}" stays as typed.
    val counted = (if (header.count == 1) tr("{name}, 1 bot") else tr("{name}, {count} bots"))
        .replace("{count}", "${header.count}").replace("{name}", header.name)
    // The dot, said: its rows, which would say it, are folded away.
    val spoken = dot?.let { counted + ", " + translate(it.label) } ?: counted
    val tap = if (actions.isEmpty() && drag == null) Modifier.clickable(role = Role.Button, onClick = toggle)
        else Modifier.contextActions(onClick = toggle, reorder = drag) { actions }.semantics { role = Role.Button }
    Row(modifier.fillMaxWidth().then(tap)
        // One spoken line for the whole header (the count and the badge say nothing alone): clear the parts, then describe it.
        .clearAndSetSemantics {
            heading()
            customActions = moveActions(translate, move)
            stateDescription = state
            contentDescription = spoken
        }
        .overRows(), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Text(header.name, Modifier.weight(1f, fill = false), style = Type.footnote.semibold, color = Palette.secondary,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("${header.count}", style = Type.footnote, color = Palette.tertiary)
        }
        Spacer(Modifier.width(Space.s8))
        // The dot sits at the trailing edge, next to the chevron, as on iPhone and the desktop.
        AnimatedVisibility(dot != null, Modifier.padding(end = Space.s6), enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            // Keeps the last dot while it fades out.
            val shown = remember { mutableStateOf(dot) }
            if (dot != null) shown.value = dot
            shown.value?.let { NotificationDotView(it) }
        }
        Symbol("chevron.down", Modifier.rotate(turn), size = 14.dp, tint = Palette.tertiary)
    }
}

/** A plain label, "Pinned" or the "Bots" over the bots in no section, set like a header's name; it folds nothing. [drag] moves what
 *  is under it among the sections. */
@Composable internal fun RosterLabel(title: String, modifier: Modifier = Modifier, drag: ContextDrag? = null, move: (Int) -> Unit = {}) {
    val translate = translator()
    Text(tr(title), modifier.fillMaxWidth().then(if (drag == null) Modifier else Modifier.contextActions(reorder = drag) { emptyList() }).semantics {
        heading()
        if (drag != null) customActions = moveActions(translate, move)
    }.overRows(), style = Type.footnote.semibold, color = Palette.secondary)
}

/** A heading's place over the list's rows: its words start where their marks do. */
private fun Modifier.overRows() = padding(start = Space.s12, end = Space.s12, top = Space.s12, bottom = Space.s6)

/** A Group by status heading over the bots in no section (desktop `StatusLabel`): the group's name and how many bots it has. */
@Composable internal fun StatusLabel(line: RosterLine.Status, modifier: Modifier = Modifier) {
    val title = tr(line.group.title(bots = true))
    Row(modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = "$title, ${line.count}"; heading() }.overRows(),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Text(title, Modifier.weight(1f, fill = false), style = Type.footnote.semibold, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text("${line.count}", style = Type.footnote, color = Palette.tertiary)
    }
}

/**
 * The row's "Move to section" submenu: each other section there is (by the name the user gave it, never translated), a new one,
 * and none when the bot is in one; [move] puts the bot in a section (null: out of its own).
 */
internal fun sectionMenu(bot: Bot, sections: List<String>, move: (String?) -> Unit, newSection: () -> Unit): MenuItem {
    val others = sections.filter { it != bot.section }.map { name -> MenuItem(name, icon = "tray", verbatim = true) { move(name) } }
    return MenuItem("Move to section", icon = "tray", children = others + listOfNotNull(
        MenuItem("New section…", icon = "plus", divider = others.isNotEmpty(), action = newSection),
        if (bot.section != null) MenuItem("Remove from section", icon = "minus.circle") { move(null) } else null,
    ))
}

/** The header's menu: rename the section, or remove it (its bots stay, without a section). */
internal fun sectionActions(rename: () -> Unit, remove: () -> Unit): List<MenuItem> = listOf(
    MenuItem("Rename section…", icon = "pencil", action = rename),
    MenuItem("Remove section", icon = "xmark.circle", action = remove),
)
