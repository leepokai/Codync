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
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.style.TextOverflow
import com.codync.android.core.Bot
import com.codync.android.core.GroupDraft
import com.codync.android.core.RemoteMember
import com.codync.android.core.remoteBotGroups
import com.codync.android.design.*

/**
 * Change a group chat's or Shared Space's name, what it's for and who's in it (iOS `GroupEditorView`); new groups start in [NewGroupView].
 * Bots are picked like recipients: members on top, a search, and the bots not in it yet.
 */
@Composable internal fun GroupEditor(state: AppState, initial: GroupDraft, store: AppStore) {
    val dismiss = LocalDismissModal.current
    var draft by remember(initial.id) { mutableStateOf(initial) }
    var query by remember { mutableStateOf("") }
    var adding by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val saving = "editor" in state.busy
    val pickedLocal = draft.members.mapNotNull { id -> state.bots.firstOrNull { it.id == id } }
    val pickedFaces = pickedLocal.map { AvatarFace(it.avatarShape, it.avatarColor, it.status) } +
        draft.remoteMembers.map { AvatarFace(it.avatarShape, it.avatarColor, "idle") }
    val q = query.trim()
    val candidates = roster(state.bots).filter { it.kind != "group" && it.id !in draft.members && it.name.contains(q, ignoreCase = true) }
    val remoteCandidates = state.network.remoteBotGroups(state.sharedSpaces, draft.remoteMembers).flatMap { it.bots }.filter { remote ->
        draft.remoteMembers.none { it.address.equals(remote.address, ignoreCase = true) } &&
            (q.isEmpty() || remote.name.contains(q, ignoreCase = true) || remote.computer.contains(q, ignoreCase = true))
    }
    val shared = draft.isSharedSpace || draft.remoteMembers.isNotEmpty()
    val defaultName = (pickedLocal.map(Bot::name) + draft.remoteMembers.map(RemoteMember::name)).joinToString(", ").ifEmpty { "Name" }
    fun toggle(id: String) {
        draft = draft.copy(members = if (id in draft.members) draft.members - id else draft.members + id)
        query = ""
    }
    fun toggleRemote(remote: RemoteMember) {
        val exists = draft.remoteMembers.any { it.address.equals(remote.address, ignoreCase = true) }
        draft = draft.copy(remoteMembers = if (exists) draft.remoteMembers.filterNot { it.address.equals(remote.address, ignoreCase = true) } else draft.remoteMembers + remote)
        query = ""
    }
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader(if (shared) "Shared space" else "Group chat") {
            if (saving) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Save", "checkmark", enabled = draft.members.isNotEmpty() || draft.remoteMembers.isNotEmpty()) {
                store.saveGroup(draft) { dismiss() }
            }
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(28.dp)) {
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                GroupAvatar(pickedFaces, 84.dp)
                PlainTextField(draft.name, { draft = draft.copy(name = it) }, Modifier.fillMaxWidth().padding(top = 6.dp), defaultName, singleLine = true,
                    style = Type.title2.semibold.copy(textAlign = TextAlign.Center))
                PlainTextField(draft.description, { draft = draft.copy(description = it) }, Modifier.fillMaxWidth(), "What this group works on",
                    style = Type.subheadline.copy(textAlign = TextAlign.Center, color = Palette.secondary), maxLines = 4)
            }
            Column(Modifier.fillMaxWidth().animateContentSize(Motion.layoutSize)) {
                Text("Members", Modifier.padding(bottom = 4.dp), style = Type.subheadline.semibold, color = Palette.secondary)
                for (bot in pickedLocal) MemberRow(bot, state.bots) { IconButton("Remove ${bot.name}", "xmark") { toggle(bot.id) } }
                for (remote in draft.remoteMembers) RemoteMemberRow(remote) { IconButton("Remove ${remote.name}", "xmark") { toggleRemote(remote) } }
                if (adding) {
                    Box(Modifier.padding(vertical = 6.dp)) {
                        FieldBox(query, { query = it }, "Search bots", fill = Palette.surface, imeAction = ImeAction.Done,
                            actions = KeyboardActions(onDone = {
                                candidates.firstOrNull()?.let { toggle(it.id) } ?: remoteCandidates.firstOrNull()?.let { toggleRemote(it) }
                            }))
                    }
                    for (bot in candidates) Box(Modifier.plainButton { toggle(bot.id) }.semantics(mergeDescendants = true) { contentDescription = "Add ${bot.name}" }) {
                        MemberRow(bot, state.bots, dimmed = true) { Symbol("plus.circle", size = 20.dp, tint = Palette.secondary) }
                    }
                    for (remote in remoteCandidates) Box(Modifier.plainButton { toggleRemote(remote) }.semantics(mergeDescendants = true) { contentDescription = "Add ${remote.name}" }) {
                        RemoteMemberRow(remote, dimmed = true) { Symbol("plus.circle", size = 20.dp, tint = Palette.secondary) }
                    }
                } else if (candidates.isNotEmpty() || remoteCandidates.isNotEmpty()) Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).plainButton { adding = true },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    Box(Modifier.width(32.dp), contentAlignment = Alignment.Center) { Symbol("plus", size = 18.dp, tint = Palette.secondary) }
                    Text("Add Member", style = Type.body, color = Palette.secondary)
                }
                Text(
                    tr(if (shared) "Shared space syncs across participating computers over codync-network."
                    else "Everyone answers in turn unless you @mention someone."),
                    Modifier.padding(top = 10.dp),
                    style = Type.caption,
                    color = Palette.tertiary,
                )
            }
            GroupLimits(draft.limits) { draft = draft.copy(limits = it) }
            AnimatedVisibility(state.error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                Text(state.error.orEmpty(), style = Type.footnote, color = Palette.danger)
            }
            LinkButton(if (shared) "Delete shared space" else "Delete group chat", color = Palette.danger) { confirmDelete = true }
        }
    }
    val group = state.bots.firstOrNull { it.id == draft.id }
    ConfirmationDialog("Delete ${group?.name ?: if (shared) "shared space" else "group chat"}?", confirmDelete, { confirmDelete = false }, "Its bots and their own chats stay.") {
        listOf(DialogAction(if (shared) "Delete shared space" else "Delete group chat", destructive = true) { group?.let { store.deleteBot(it) { dismiss() } } })
    }
}

/** A member or candidate: avatar, name, and a trailing control. */
@Composable private fun MemberRow(bot: Bot, bots: List<Bot>, dimmed: Boolean = false, trailing: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        BotAvatar(bot, bots, 32.dp)
        Text(bot.name, Modifier.weight(1f), style = Type.body, color = if (dimmed) Palette.secondary else Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        trailing()
    }
}

@Composable private fun RemoteMemberRow(remote: RemoteMember, dimmed: Boolean = false, trailing: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        CharacterAvatar(remote.avatarShape, remote.avatarColor, 32.dp)
        Column(Modifier.weight(1f)) {
            Text(remote.name, style = Type.body, color = if (dimmed) Palette.secondary else Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (remote.computer.isNotEmpty()) {
                Text(remote.computer, style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        trailing()
    }
}
