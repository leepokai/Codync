package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.GroupDraft
import com.codync.android.core.RemoteBot
import com.codync.android.design.*

/**
 * A new group chat, in the look of the page it is changed on later (iOS `NewGroupView`): its name, and every bot it can take
 * in as a row, which a tap picks or leaves out. What it works on is set later, in [GroupEditor].
 */
@Composable fun NewGroupView(state: AppState, store: AppStore) {
    var name by remember { mutableStateOf("") }
    var members by remember { mutableStateOf(emptyList<String>()) }
    var remote by remember { mutableStateOf(emptyList<RemoteBot>()) }
    val dismiss = LocalDismissModal.current
    val bots = roster(state.bots).filter { it.kind != "group" }
    val offered = rememberGroupCandidates(state, store)
    val here = members.mapNotNull { id -> bots.firstOrNull { it.id == id } }
    val picked = here + remote.map(RemoteBot::face)
    Column(Modifier.fillMaxSize().background(Palette.background)) {
        ModalHeader("New group chat") {
            if ("editor" in state.busy) Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) { Spinner() }
            else IconButton("Create", "checkmark", enabled = picked.isNotEmpty()) {
                store.saveGroup(GroupDraft(name = name, members = here.map(Bot::id), remote = remote.ifEmpty { null })) { dismiss() }
            }
        }
        // Over the rows, in sight however many there are.
        AnimatedVisibility(state.error != null, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            Text(tr(state.error.orEmpty()), Modifier.fillMaxWidth().padding(horizontal = Space.s20, vertical = Space.s8), style = Type.footnote,
                color = Palette.danger, textAlign = TextAlign.Center)
        }
        GroupPage({ GroupAvatar(picked.map { AvatarFace(it.avatarShape, it.avatarColor, it.status) }, 84.dp) }) {
            CardSection { row { GroupNameField(name, picked.joinToString(", ") { it.name }.ifEmpty { "Name your group" }) { name = it } } }
            MembersSection("A bot on another computer takes part once you allow it there.".takeIf { remote.isNotEmpty() }) {
                if (bots.isEmpty() && offered.isEmpty()) row {
                    Text(tr("No bots yet. Create a bot first."), style = Type.subheadline, color = Palette.secondary)
                }
                for (bot in bots) choiceRow(bot, state.bots, bot.id in members) { members = if (bot.id in members) members - bot.id else members + bot.id }
                for ((computer, others) in offered.groupBy(RemoteBot::computer)) {
                    heading {
                        Column {
                            CandidatesHeading(computer, others)
                            if (others.none { it.online }) Text(others.first().line(translator()), style = Type.caption, color = Palette.tertiary)
                        }
                    }
                    for (bot in others) choiceRow(bot.face, state.bots, bot in remote) { remote = if (bot in remote) remote - bot else remote + bot }
                }
            }
        }
    }
}

/** A bot to pick, ticked once it is. */
private fun CardRows.choiceRow(bot: Bot, bots: List<Bot>, picked: Boolean, toggle: () -> Unit) = row(toggle) {
    Box(Modifier.semantics { contentDescription = bot.name; selected = picked }) {
        MemberRow(bot, bots) {
            Crossfade(picked, animationSpec = Motion.fade(), label = "Picked") { on ->
                Symbol(if (on) "checkmark.circle.fill" else "circle", size = 20.dp, tint = if (on) Palette.accent else Palette.tertiary)
            }
        }
    }
}
