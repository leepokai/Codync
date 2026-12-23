package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/** A conversation in a chat or a thread of the bot [owner] (iOS `ConversationCapsuleRow`): who it is with, how it stands
 *  and what it is held to, then what it was about; never what was said. A tap opens it, at the card of what it settled
 *  on. One that settled with no conversation to open shows that card under it. [entries] is a run of messages that lead
 *  to one conversation, oldest first. */
@Composable internal fun ConversationCapsuleRow(owner: String, entries: List<Entry>, state: AppState, store: AppStore) {
    val id = entries.lastOrNull()?.conversationId
    val conversation = state.bots.firstOrNull { it.id == id }
    val capsule = conversationCapsule(entries, conversation)
    val inPlace = capsule.conclusion?.takeIf { conversation == null }
    var shown by remember(entries.first().id) { mutableStateOf(false) }
    val place = capsule.place?.let { fill(tr("on {computer}"), "computer" to it) }
    val lead = capsule.lead?.let { fill(tr(it), "count" to capsule.count.toString()) }
    val quiet = if (capsule.failed) Palette.danger else Palette.secondary
    // One label for the whole line (iOS `.combine`): a merged node otherwise reports only its first text.
    val label = listOfNotNull(lead, capsule.name, place, capsule.app, capsule.topic, capsule.state?.let { tr(it) }, capsule.level?.let { tr(it.label) }).joinToString(" ")
    val hint = tr(if (inPlace == null) "Open conversation" else if (shown) "Show less" else "Show more")
    // In a thread opened over a chat, maybe over this very conversation: the sheet makes way for it.
    val closeSheet = LocalDismissModal.current
    val rowWillToggle = LocalRowWillToggle.current
    val open = {
        if (conversation != null || !shown) Analytics.capture(AnalyticsEvent.ConversationOpened(conversation != null, capsule.conclusion != null))
        if (conversation != null) { closeSheet(); store.openExchange(conversation.id, capsule.anchor) } else { rowWillToggle(); shown = !shown }
    }
    Column(Modifier.fillMaxWidth().padding(vertical = Space.s6), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.plainButton(enabled = conversation != null || inPlace != null, action = open)
            .clearAndSetSemantics { contentDescription = label; onClick(hint) { open(); true } }
            .clip(CircleShape).background(Palette.field).padding(horizontal = Space.s10, vertical = Space.s6),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            if (capsule.failed) Symbol("exclamationmark.triangle.fill", size = 13.dp, tint = Palette.danger)
            ConversationSide(conversation?.otherSide(entries, owner), conversation, state)
            lead?.let { Text(it, style = Type.footnote, color = quiet, maxLines = 1) }
            // Too long for its line, what it was about gives way first, then the name; what follows them is never cut.
            val who = buildAnnotatedString {
                withStyle(Type.footnote.semibold.toSpanStyle().copy(color = if (capsule.failed) Palette.danger else Palette.text)) { append(capsule.name) }
                place?.let { append(" $it") }
                capsule.app?.let { append("$GAP· $it") }
                capsule.topic?.let { withStyle(SpanStyle(Palette.text)) { append("$GAP· $it") } }
            }
            Text(who, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (capsule.working) ThinkingOrb(size = 13.dp, color = Palette.secondary)
            else capsule.state?.let { Text("· ${tr(it)}", style = Type.footnote, color = if (capsule.attention) Palette.attention else quiet, maxLines = 1) }
            if (capsule.attention) ThinkingOrb(ThinkingOrbState.Listening, 14.dp, Palette.warning)
            capsule.level?.let { HeldLevelMark(it) }
            if (conversation != null) Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
            else if (inPlace != null) Symbol("chevron.down", Modifier.rotate(animateFloatAsState(if (shown) 180f else 0f, Motion.layout()).value), size = 10.dp, tint = Palette.tertiary)
        }
        AnimatedVisibility(shown && inPlace != null, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
            exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
            if (inPlace != null) ConclusionCardView(inPlace.card(capsule.failed), Modifier.padding(top = Space.s10))
        }
    }
}

/** Between the capsule's words inside one text, as wide as the row's own gap (half an em). */
private const val GAP = "\u2002"

/** The face of a side: a bot's avatar, a thread's mark, nothing for one that isn't on this computer. */
@Composable private fun ConversationSide(id: String?, conversation: Bot?, state: AppState) {
    val bot = state.bots.firstOrNull { it.id == id }
    if (bot != null) BotAvatar(bot, state.bots, 18.dp)
    else if (conversation?.conversation?.threads.orEmpty().any { it.id == id }) Symbol("text.bubble", size = 12.dp, tint = Palette.secondary)
}

/** A level as a symbol and one word, in quiet ink. */
@Composable internal fun HeldLevelMark(level: HeldLevel) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol(level.symbol, size = 11.dp, tint = Palette.secondary)
        Text(tr(level.label), style = Type.footnote.medium, color = Palette.secondary, maxLines = 1)
    }
}

/** Under the box in a conversation held below Allow: what the user types there is held too. [home]: to the bot's own
 *  chat, which never is. */
@Composable internal fun ConversationHeldCaption(conversation: Bot, home: (() -> Unit)?) {
    val level = HeldLevel.of(conversation.conversation?.level) ?: return
    Row(Modifier.fillMaxWidth().padding(bottom = Space.s4), horizontalArrangement = Arrangement.spacedBy(Space.s4, Alignment.CenterHorizontally)) {
        Text(fill(tr("You type at {level} here too"), "level" to tr(level.label)), style = Type.caption, color = Palette.tertiary)
        if (home != null) Text("· ${tr("Private chat")} ›", Modifier.plainButton(action = home), style = Type.caption, color = Palette.secondary)
    }
}
