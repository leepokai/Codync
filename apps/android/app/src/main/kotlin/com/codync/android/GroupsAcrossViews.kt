package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.GroupOwner
import com.codync.android.core.RemoteBot
import com.codync.android.core.fill
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonPrimitive

/** A group on this computer takes bots of the user's other computers (`hello.groupsAcross`). */
internal val AppState.groupsAcross: Boolean get() = hello?.get("groupsAcross")?.jsonPrimitive?.booleanOrNull == true

/** The computers with a group that two of the [shown] ones have listed once, as the one it belongs to does. */
internal fun List<AppState>.withEachGroupOnce(shown: List<String> = map { it.computer.id }): List<AppState> {
    if (size < 2 || none { state -> state.bots.any { it.ownedBy != null } }) return this
    val ids = filter { it.computer.id in shown }.flatMapTo(HashSet()) { state -> state.bots.filterNot(Bot::deleted).map(Bot::id) }
    return map { state -> state.copy(bots = state.bots.filterNot { it.ownedBy?.group in ids }) }
}

/** What deleting [bot] leaves. */
internal fun deleteMessage(bot: Bot, tr: (String) -> String): String = bot.ownedBy?.let {
    fill(tr("This computer's bots leave it. The group stays on {computer}."), "computer" to it.computer)
} ?: if (bot.kind == "group") "Its bots and their own chats stay." else "Files it changed on your computer stay as they are."

/** The bots of other computers a group here can take in, asked for as its form opens. */
@Composable internal fun rememberGroupCandidates(state: AppState, store: AppStore): List<RemoteBot> {
    val offered by produceState(emptyList<RemoteBot>(), state.computer.id, state.groupsAcross) {
        value = try { store.groupCandidates() } catch (error: CancellationException) { throw error }
            // The form works without them; the link's own state says what is wrong.
            catch (_: Exception) { emptyList() }
    }
    return offered
}

/** "on laptop" beside a group's name: the computer that has it. */
@Composable internal fun OnComputer(owner: GroupOwner) {
    Text(fill(tr("on {computer}"), "computer" to owner.computer), style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** Over the bots of a computer that a group can take in: its name, and who else reads the group then. */
@Composable internal fun CandidatesHeading(computer: String, bots: List<RemoteBot>) {
    Text(computer, style = Type.footnote.medium, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    if (bots.any { it.cloud }) Text(tr("A cloud computer: its provider can read what is said in the group."), style = Type.caption, color = Palette.tertiary)
}

/** A member or candidate: avatar, name (what it says of itself under it), and a trailing control. */
@Composable internal fun MemberRow(bot: Bot, bots: List<Bot>, line: String? = null, dimmed: Boolean = false, trailing: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s14)) {
        BotAvatar(bot, bots, 32.dp)
        Column(Modifier.weight(1f)) {
            Text(bot.name, style = Type.body, color = if (dimmed) Palette.secondary else Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (line != null) Text(line, style = Type.caption, color = Palette.secondary)
        }
        trailing()
    }
}

/**
 * A group's page, where it is made, changed or only read (iOS `GroupPage`): its [faces] over the groups of rows. Over the
 * page, where it is seen however far down that is, the [error] that kept it from being saved.
 */
@Composable internal fun GroupPage(faces: @Composable () -> Unit, error: String? = null, groups: @Composable ColumnScope.() -> Unit) = Column {
    AnimatedVisibility(error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
        Text(tr(error.orEmpty()), Modifier.fillMaxWidth().padding(horizontal = Space.s20, vertical = Space.s8), style = Type.footnote,
            color = Palette.danger, textAlign = TextAlign.Center)
    }
    CardForm(padding = PaddingValues(start = Space.s20, end = Space.s20, top = Space.s8, bottom = Space.s24)) {
        Box(Modifier.align(Alignment.CenterHorizontally)) { faces() }
        groups()
    }
}

/** The bots a group has or can take in, over how they answer, and a [note] on the ones picked (iOS `MembersSection`). */
@Composable internal fun MembersSection(note: String? = null, rows: CardRows.() -> Unit) {
    val words = listOfNotNull(note, "The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.")
    CardSection("Members", footer = words.map { tr(it) }.joinToString("\n\n"), modifier = Modifier.animateContentSize(Motion.layoutSize), rows = rows)
}

/** Who is in [group], which another computer ([owner]) has: it is changed there (iOS `GroupElsewhereView`). */
@Composable internal fun GroupElsewhere(state: AppState, group: Bot, owner: GroupOwner, store: AppStore) {
    val dismiss = LocalDismissModal.current
    var confirmDelete by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("Group chat")
        GroupPage({ BotAvatar(group, state.bots, 84.dp) }) {
            CardSection {
                row { Text(group.name) }
                row {
                    Text(fill(tr("This group is on {computer}: change it there."), "computer" to owner.computer), style = Type.subheadline, color = Palette.secondary)
                }
            }
            CardSection("Members") {
                for (id in group.members) state.bots.firstOrNull { it.id == id }?.let { row { MemberRow(it, state.bots) } }
                for (bot in group.remoteMembers) row { MemberRow(bot.face, state.bots, bot.line(translator())) }
            }
            CardSection { row({ confirmDelete = true }) { Text(tr("Delete group chat"), color = Palette.danger) } }
        }
    }
    DeleteGroupDialog(group, confirmDelete, { confirmDelete = false }) { store.deleteBot(group) { dismiss() } }
}

@Composable internal fun DeleteGroupDialog(group: Bot?, shown: Boolean, dismiss: () -> Unit, delete: () -> Unit) {
    ConfirmationDialog(fill(tr("Delete {name}?"), "name" to group?.name.orEmpty()), shown, dismiss, group?.let { deleteMessage(it, translator()) }) {
        listOf(DialogAction("Delete group chat", destructive = true, action = delete))
    }
}
