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
import com.codync.android.core.Bot
import com.codync.android.core.GroupDraft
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
    val defaultName = (picked + remote.map(RemoteBot::face)).joinToString(", ") { it.name }.ifEmpty { "Name" }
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
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = Space.s20, end = Space.s20, top = Space.s8, bottom = Space.s24),
            verticalArrangement = Arrangement.spacedBy(Space.s32)) {
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                GroupAvatar((picked + remote.map(RemoteBot::face)).map { AvatarFace(it.avatarShape, it.avatarColor, it.status) }, 84.dp)
                PlainTextField(draft.name, { draft = draft.copy(name = it) }, Modifier.fillMaxWidth().padding(top = Space.s6), defaultName, singleLine = true,
                    style = Type.title2.semibold.copy(textAlign = TextAlign.Center))
                PlainTextField(draft.description, { draft = draft.copy(description = it) }, Modifier.fillMaxWidth(), "What this group works on",
                    style = Type.subheadline.copy(textAlign = TextAlign.Center, color = Palette.secondary), maxLines = 4)
            }
            Column(Modifier.fillMaxWidth().animateContentSize(Motion.layoutSize)) {
                Text(tr("Members"), Modifier.padding(bottom = Space.s4), style = Type.subheadline.semibold, color = Palette.secondary)
                for (bot in picked) MemberRow(bot, state.bots) { IconButton("Remove ${bot.name}", "xmark") { toggle(bot.id) } }
                for (bot in remote) MemberRow(bot.face, state.bots, bot.standing(group?.remoteMembers.orEmpty(), translator())) { IconButton("Remove ${bot.name}", "xmark") { toggle(bot) } }
                if (adding) {
                    Box(Modifier.padding(vertical = Space.s6)) {
                        FieldBox(query, { query = it }, "Search bots", fill = Palette.surface, imeAction = ImeAction.Done,
                            actions = KeyboardActions(onDone = { candidates.firstOrNull()?.let { toggle(it.id) } ?: others.values.firstOrNull()?.firstOrNull()?.let(::toggle) }))
                    }
                    for (bot in candidates) CandidateRow(bot, state.bots) { toggle(bot.id) }
                    for ((computer, bots) in others) {
                        CandidatesHeading(computer, bots, Modifier.padding(top = Space.s12))
                        for (bot in bots) CandidateRow(bot.face, state.bots, if (bot.online) null else bot.line(translator())) { toggle(bot) }
                    }
                    if (others.isNotEmpty()) Text(tr("A bot on another computer takes part once you allow it there."), style = Type.caption, color = Palette.tertiary)
                } else if (candidates.isNotEmpty() || others.isNotEmpty()) Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).plainButton { adding = true },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s14)) {
                    Box(Modifier.width(32.dp), contentAlignment = Alignment.Center) { Symbol("plus", size = 18.dp, tint = Palette.secondary) }
                    Text(tr("Add Member"), style = Type.body, color = Palette.secondary)
                }
                Text(tr("The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."), Modifier.padding(top = Space.s10), style = Type.caption, color = Palette.tertiary)
            }
            GroupLimits(draft.limits) { draft = draft.copy(limits = it) }
            AnimatedVisibility(state.error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                Text(tr(state.error.orEmpty()), style = Type.footnote, color = Palette.danger)
            }
            LinkButton("Delete group chat", color = Palette.danger) { confirmDelete = true }
        }
    }
    DeleteGroupDialog(group, confirmDelete, { confirmDelete = false }) { group?.let { store.deleteBot(it) { dismiss() } } }
}

/** A bot the group doesn't have yet; a tap adds it. */
@Composable private fun CandidateRow(bot: Bot, bots: List<Bot>, line: String? = null, add: () -> Unit) {
    val label = fill(tr("Add {name}"), "name" to bot.name)
    Box(Modifier.plainButton(action = add).semantics(mergeDescendants = true) { contentDescription = label }) {
        MemberRow(bot, bots, line, dimmed = true) { Symbol("plus.circle", size = 20.dp, tint = Palette.secondary) }
    }
}
