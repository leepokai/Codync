package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.GroupDraft
import com.codync.android.core.OneLine
import com.codync.android.core.RemoteBot
import com.codync.android.core.fill
import com.codync.android.design.*

/**
 * Change a group chat's name, what it's for and who's in it (iOS `GroupEditorView`); new groups start in [NewGroupView].
 * Bots are picked like recipients: members on top, a search, and the bots not in it yet, those of the user's other
 * computers under their computer's name. A group another computer has is changed there ([GroupElsewhere]).
 */
@Composable internal fun GroupEditor(state: AppState, initial: GroupDraft, store: AppStore) {
    val group = state.bots.firstOrNull { it.id == initial.id }
    group?.ownedBy?.let { return GroupElsewhere(state, group, it, store) }
    val dismiss = LocalDismissModal.current
    val offered = rememberGroupCandidates(state, store)
    var draft by remember(initial.id) { mutableStateOf(initial) }
    var query by remember { mutableStateOf("") }
    var adding by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val saving = "editor" in state.busy
    val picked = draft.members.mapNotNull { id -> state.bots.firstOrNull { it.id == id } }
    val candidates = roster(state.bots).filter { it.kind != "group" && it.id !in draft.members && it.name.contains(query.trim(), ignoreCase = true) }
    val remote = draft.remote.orEmpty()
    val others = offered.filter { bot -> remote.none { it.id == bot.id } && bot.name.contains(query.trim(), ignoreCase = true) }.groupBy(RemoteBot::computer)
    val faces = picked + remote.map(RemoteBot::face)
    val defaultName = faces.joinToString(", ") { it.name }.ifEmpty { "Name" }
    fun toggle(id: String) {
        draft = draft.copy(members = if (id in draft.members) draft.members - id else draft.members + id)
        query = ""
    }
    fun toggle(bot: RemoteBot) {
        draft = draft.copy(remote = if (remote.any { it.id == bot.id }) remote.filterNot { it.id == bot.id } else remote + bot)
        query = ""
    }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("Group chat") {
            if (saving) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Save", "checkmark", enabled = draft.members.isNotEmpty() || remote.isNotEmpty()) {
                store.saveGroup(draft) { dismiss() }
            }
        }
        GroupPage({ GroupAvatar(faces.map { AvatarFace(it.avatarShape, it.avatarColor, it.status) }, 84.dp) }) {
            CardSection {
                row { GroupNameField(draft.name, defaultName) { draft = draft.copy(name = it) } }
                row {
                    PlainTextField(draft.description, { draft = draft.copy(description = it) }, Modifier.fillMaxWidth(), "What this group works on",
                        style = Type.subheadline.copy(color = Palette.secondary))
                }
            }
            CardSection("Members", footer = "The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.",
                modifier = Modifier.animateContentSize(Motion.layoutSize)) {
                for (bot in picked) row { MemberRow(bot, state.bots) { RemoveButton(bot.name) { toggle(bot.id) } } }
                for (bot in remote) row { MemberRow(bot.face, state.bots, bot.standing(group?.remoteMembers.orEmpty(), translator())) { RemoveButton(bot.name) { toggle(bot) } } }
                if (adding) {
                    row {
                        AddRow("magnifyingglass") {
                            PlainTextField(query, { query = it }, Modifier.weight(1f), "Search bots", singleLine = true, imeAction = ImeAction.Done,
                                actions = KeyboardActions(onDone = { candidates.firstOrNull()?.let { toggle(it.id) } ?: others.values.firstOrNull()?.firstOrNull()?.let(::toggle) }))
                        }
                    }
                    for (bot in candidates) candidateRow(bot, state.bots) { toggle(bot.id) }
                    for ((computer, bots) in others) {
                        heading { Column { CandidatesHeading(computer, bots) } }
                        for (bot in bots) candidateRow(bot.face, state.bots, { if (bot.online) null else bot.line(translator()) }) { toggle(bot) }
                    }
                    if (others.isNotEmpty()) row { Text(tr("A bot on another computer takes part once you allow it there."), style = Type.caption, color = Palette.secondary) }
                } else if (candidates.isNotEmpty() || others.isNotEmpty()) row({ adding = true }) { AddRow("plus") { Text(tr("Add Member")) } }
            }
            GroupLimits(draft.limits) { draft = draft.copy(limits = it) }
            AnimatedVisibility(state.error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                Text(tr(state.error.orEmpty()), style = Type.footnote, color = Palette.danger)
            }
            CardSection { row({ confirmDelete = true }) { Text(tr("Delete group chat"), color = Palette.danger) } }
        }
    }
    DeleteGroupDialog(group, confirmDelete, { confirmDelete = false }) { group?.let { store.deleteBot(it) { dismiss() } } }
}

/** A group's name, whole however long: the field wraps, but what it holds is one line, and Return ends the typing. */
@Composable internal fun GroupNameField(name: String, prompt: String, change: (String) -> Unit) {
    val focus = LocalFocusManager.current
    PlainTextField(name, { typed -> OneLine.edited(name, typed)?.let(change) ?: focus.clearFocus() }, Modifier.fillMaxWidth(), prompt,
        imeAction = ImeAction.Done, actions = KeyboardActions(onDone = { focus.clearFocus() }))
}

/** Takes the member called [name] out, its glyph at the rows' edge, and no taller than the face. */
@Composable private fun RemoveButton(name: String, action: () -> Unit) =
    IconButton("Remove $name", "xmark", Modifier.offset(x = Space.s8).height(32.dp), action = action)

/** A row under the members that adds one, its symbol where their faces are. */
@Composable private fun AddRow(symbol: String, words: @Composable RowScope.() -> Unit) =
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s14)) {
        Box(Modifier.width(32.dp), contentAlignment = Alignment.Center) { Symbol(symbol, size = 20.dp, tint = Palette.secondary) }
        words()
    }

/** A bot the group doesn't have yet; a tap adds it. */
private fun CardRows.candidateRow(bot: Bot, bots: List<Bot>, line: @Composable () -> String? = { null }, add: () -> Unit) = row(add) {
    val label = fill(tr("Add {name}"), "name" to bot.name)
    Box(Modifier.semantics { contentDescription = label }) {
        MemberRow(bot, bots, line(), dimmed = true) { Symbol("plus.circle", size = 20.dp, tint = Palette.secondary) }
    }
}
