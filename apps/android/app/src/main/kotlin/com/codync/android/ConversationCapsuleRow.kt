package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*

/** A conversation in a chat or a thread that is one of its sides (iOS `ConversationCapsuleRow`): who it is with, the level
 *  held there and how it stands, never what was said. A tap opens it. What it settled on goes under it. [entries] is a run
 *  of notices that lead to one conversation, oldest first. */
@Composable internal fun ConversationCapsuleRow(botId: String, entries: List<Entry>, state: AppState, store: AppStore) {
    val id = entries.lastOrNull()?.conversationId
    val conversation = state.bots.firstOrNull { it.id == id }
    val capsule = conversationCapsule(entries, conversation)
    val place = capsule.place?.let { fill(tr("on {computer}"), "computer" to it) }
    val lead = fill(tr(capsule.lead), "count" to capsule.count.toString())
    val quiet = if (capsule.failed) Palette.danger else Palette.secondary
    // One label for the whole line (iOS `.combine`): a merged node otherwise reports only its first text.
    val label = listOfNotNull(lead, capsule.name, place, capsule.app, capsule.state?.let { tr(it) }, capsule.level?.let { tr(it.label) }).joinToString(" ")
    // In a thread opened over a chat, maybe over this very conversation: the sheet makes way for it.
    val closeSheet = LocalDismissModal.current
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.plainButton {
            Analytics.capture(AnalyticsEvent.ConversationOpened(conversation != null))
            if (conversation != null) { closeSheet(); store.openExchange(conversation.id, entries.firstNotNullOfOrNull { it.conversationAnchor }) }
        }.clearAndSetSemantics { contentDescription = label }.clip(CircleShape).background(Palette.field).padding(horizontal = 10.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            if (capsule.failed) Symbol("exclamationmark.triangle.fill", size = 13.dp, tint = Palette.danger)
            ConversationSide(conversation?.members?.firstOrNull { it != botId }, conversation, state)
            Text(lead, style = Type.footnote, color = quiet, maxLines = 1)
            // The name gives way to what follows it, never the other way round.
            val who = buildAnnotatedString {
                withStyle(Type.footnote.semibold.toSpanStyle().copy(color = if (capsule.failed) Palette.danger else Palette.text)) { append(capsule.name) }
                place?.let { append(" $it") }
            }
            Text(who, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            capsule.app?.let { Text("· $it", style = Type.footnote, color = Palette.secondary, maxLines = 1) }
            if (capsule.working) ThinkingOrb(size = 13.dp, color = Palette.secondary)
            else capsule.state?.let { Text("· ${tr(it)}", style = Type.footnote, color = if (capsule.attention) Palette.attention else quiet, maxLines = 1) }
            if (capsule.attention) ThinkingOrb(ThinkingOrbState.Listening, 14.dp, Palette.warning)
            capsule.level?.let { ConversationLevelMark(it) }
            if (conversation != null) Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
        }
        capsule.conclusion?.let {
            Text(it.text, style = Type.footnote, color = Palette.secondary, textAlign = TextAlign.Center)
            val held = ConversationLevel.of(it.level)?.takeIf { level -> level != ConversationLevel.Allow }
            if (held != null) Text(fill(tr("From {name}, at {level}"), "name" to it.from, "level" to tr(held.label)),
                style = Type.caption, color = Palette.tertiary, textAlign = TextAlign.Center)
        }
    }
}

/** The face of a side: a bot's avatar, a thread's mark, nothing for one that isn't on this computer. */
@Composable private fun ConversationSide(id: String?, conversation: Bot?, state: AppState) {
    val bot = state.bots.firstOrNull { it.id == id }
    if (bot != null) BotAvatar(bot, state.bots, 18.dp)
    else if (conversation?.conversation?.threads.orEmpty().any { it.id == id }) Symbol("text.bubble", size = 12.dp, tint = Palette.secondary)
}

/** A level as a symbol and one word, in quiet ink. */
@Composable internal fun ConversationLevelMark(level: ConversationLevel) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        Symbol(level.symbol, size = 11.dp, tint = Palette.secondary)
        Text(tr(level.label), style = Type.footnote.medium, color = Palette.secondary, maxLines = 1)
    }
}

/** Under the box in a conversation held below Allow: what the user types there is held too. [home]: to the bot's own
 *  chat, which never is. */
@Composable internal fun ConversationHeldCaption(conversation: Bot, home: (() -> Unit)?) {
    val level = ConversationLevel.of(conversation.conversation?.level)?.takeIf { it != ConversationLevel.Allow } ?: return
    Row(Modifier.fillMaxWidth().padding(bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally)) {
        Text(fill(tr("You type at {level} here too"), "level" to tr(level.label)), style = Type.caption, color = Palette.tertiary)
        if (home != null) Text("· ${tr("Private chat")} ›", Modifier.plainButton(action = home), style = Type.caption, color = Palette.secondary)
    }
}
