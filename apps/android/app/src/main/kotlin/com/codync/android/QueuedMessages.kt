package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** While the bot works (anywhere: a room, a routine), the user's waiting messages show above the composer instead of in
 *  the chat (iOS `queue(working:)`), oldest first. A bot that isn't working starts them at once. One for a group on another
 *  computer shows there whatever the bots do, until that computer has it. */
internal fun queuedMessages(chat: List<Entry>, working: Boolean): List<Entry> =
    chat.filter { working && it.isQueued || it.isUndelivered }.sortedBy(Entry::seq)

/** A queued message is sent now (`steer`) or taken back (`unqueue`) on a computer that works with this app ([hostSupported]); before its `hello` (offline) it only shows. */
internal val AppState.supportsQueueActions: Boolean
    get() = hostSupported

/**
 * The user's messages waiting behind the bot's work, as iOS `QueuedMessages`: each one line, brought back to the box to
 * edit ([edit], on a host that does), sent now into the running turn ([steer]) or taken back ([remove]): the chat's own
 * unless said (a thread's go by its task). One for a group on another computer goes once that one answers, a bot's of this
 * computer too, which isn't the user's to edit.
 */
@Composable internal fun QueuedMessages(entries: List<Entry>, state: AppState, store: AppStore, modifier: Modifier = Modifier,
    steer: (Entry) -> Unit = { store.steer(it) }, remove: (Entry) -> Unit = { store.unqueue(it) }, edit: ((Entry) -> Unit)? = null) {
    // The card keeps its last rows while it folds away.
    var shown by remember { mutableStateOf(entries) }
    if (entries.isNotEmpty() && entries != shown) shown = entries
    val actions = state.supportsQueueActions
    val edits = edit.takeIf { state.supportsRecall }
    val scroll = rememberScrollState()
    val newest = entries.lastOrNull()
    // It stays where it is, the oldest (next to go) in view; a message sent from here shows that it arrived.
    LaunchedEffect(newest?.id) {
        if (newest?.clientNonce != null && newest.clientNonce == store.lastSentNonce) {
            withFrameNanos {} // Its row is laid out by then, so the scroll takes it in.
            scroll.animateScrollTo(scroll.maxValue)
        }
    }
    AnimatedVisibility(entries.isNotEmpty(), modifier, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
        exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        // A long queue scrolls, so every row stays in reach and the chat keeps its room.
        Column(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface).keepsTaps().animateContentSize(Motion.layoutSize),
            horizontalAlignment = Alignment.CenterHorizontally) {
            if (scroll.canScrollForward || scroll.canScrollBackward) {
                val count = "${tr("Queued")} · ${shown.size}"
                Text(if (scroll.canScrollForward) "$count ↓" else count, Modifier.padding(top = Space.s4),
                    style = Type.caption, color = Palette.secondary)
            }
            Box(Modifier.heightIn(max = 190.dp).verticalScroll(scroll).padding(vertical = Space.s2)) {
                RowsToScroll(least = 1) {
                    for (entry in shown) key(entry.id) {
                        QueuedRow(entry, state, actions, steering = queuedKey(entry) in state.busy || entry.isSteering, steer = { steer(entry) }, remove = { remove(entry) },
                            edit = edits?.takeIf { entry.kind == "user" }?.let { { it(entry) } })
                    }
                }
            }
        }
    }
}

@Composable private fun QueuedRow(entry: Entry, state: AppState, actions: Boolean, steering: Boolean, steer: () -> Unit, remove: () -> Unit,
    edit: (() -> Unit)?) {
    Row(Modifier.fillMaxWidth().padding(start = Space.s14, end = Space.s4), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
        val files = entry.attachments
        // Its files show as a symbol, and by name when it has no words.
        if (files.isNotEmpty()) Symbol(if (files.all { it.isImage }) "photo" else "doc", size = 13.dp, tint = Palette.secondary,
            modifier = Modifier.padding(end = Space.s4))
        val text = entry.replyQuote.text.ifEmpty { files.joinToString(", ") { it.name } }
        val author = if (entry.kind == "agent") "${state.authorName(entry.data.text("author")) ?: tr("A deleted bot")}: " else ""
        Column(Modifier.weight(1f).padding(vertical = if (actions) 0.dp else Space.s8)) {
            Text(author + messagePreview(text), style = Type.subheadline, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (entry.isUndelivered) {
                val error = entry.data.text("error")
                Text(error?.let { tr(it) } ?: fill(tr("Waits for {computer}"), "computer" to entry.waitsFor.orEmpty()), style = Type.caption,
                    color = if (error == null) Palette.tertiary else Palette.danger, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (actions) {
            if (edit != null) IconButton("Edit", "pencil", enabled = !steering, action = edit)
            if (!entry.isUndelivered) IconButton("Send now", "arrow.turn.down.right", enabled = !steering, action = steer)
            IconButton("Remove", "trash", enabled = !steering, action = remove)
        }
    }
}
