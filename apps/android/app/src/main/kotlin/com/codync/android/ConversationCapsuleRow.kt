package com.codync.android

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.core.Asked
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** One round of a conversation, or work handed out, in a chat or a thread of the bot [owner] (iOS `ConversationCapsuleRow`):
 *  who it is with, what it is about, how it stands and what it is held to; never what was said. A tap opens the page at that
 *  round. One with no page to open shows what came of it under it. */
@Composable internal fun ConversationCapsuleRow(owner: String, entry: Entry, link: ConversationLink, state: AppState, store: AppStore) {
    val page = state.bots.firstOrNull { it.id == link.id }
    val peer = page?.conversation?.peer
    val stands = link.capsuleState(page)
    val inPlace = link.words.takeIf { page == null }
    var shown by rememberSaveable(entry.id) { mutableStateOf(false) }
    val name = peer?.label ?: link.name
    val place = peer?.place?.let { fill(tr("on {computer}"), "computer" to it) }
    // One label for the whole line (iOS `.combine`): a merged node otherwise reports only its first text.
    val several = link.with.map { one -> listOfNotNull(one.name, one.state?.let { tr(it.label) }).joinToString(" ") }
    val label = listOfNotNull(several.joinToString(", ").ifEmpty { name }, place, link.app, link.topic, stands.label?.let { tr(it) }, link.level?.let { tr(it.label) }).joinToString(" ")
    val hint = tr(if (inPlace == null) "Open conversation" else if (shown) "Show less" else "Show more")
    // In a thread opened over a chat, maybe over this very conversation: the sheet makes way for it.
    val closeSheet = LocalDismissModal.current
    val rowWillToggle = LocalRowWillToggle.current
    val opens = page != null || inPlace != null
    val open = {
        if (page != null || !shown) Analytics.capture(AnalyticsEvent.ConversationOpened(page != null, link.brought))
        if (page != null) { closeSheet(); store.openExchange(page.id, entry.conversationAnchor) } else { rowWillToggle(); shown = !shown }
    }
    // Center the whole record, including the status and chevron.
    Column(Modifier.fillMaxWidth().padding(top = Space.s6, bottom = Space.s2), horizontalAlignment = Alignment.CenterHorizontally) {
        val large = largeText()
        HeadAndRest(large, Space.s6, Modifier.plainButton(enabled = opens, action = open)
            .clearAndSetSemantics { contentDescription = label; if (opens) onClick(hint) { open(); true } }
            .clip(if (large) RoundedRectangle(Radius.l) else CircleShape).background(Palette.field)
            .padding(horizontal = if (large) Space.s16 else Space.s10, vertical = Space.s6), head = { room ->
            if (stands.failed) Symbol("exclamationmark.triangle.fill", size = 13.dp, tint = Palette.danger)
            if (link.group && page != null) BotAvatar(page, state.bots, 18.dp, animated = false)
            when (val mark = link.mark(owner, state.bots)) {
                ConversationMark.Thread -> Symbol("text.bubble", size = 13.dp, tint = Palette.secondary)
                is ConversationMark.Avatar -> BotAvatar(mark.bot, state.bots, 18.dp)
                null -> {}
            }
            if (link.with.isNotEmpty()) {
                SeveralAsked(link.with, link.topic, state, room)
            } else {
                // Too long for its line, what it is about gives way first, then the name; what follows them is never cut.
                val who = buildAnnotatedString {
                    withStyle(Type.footnote.semibold.toSpanStyle().copy(color = if (stands.failed) Palette.danger else Palette.text)) { append(name) }
                    place?.let { append(" $it") }
                    link.app?.let { append("$GAP· $it") }
                    link.topic?.let { withStyle(SpanStyle(Palette.text)) { append("$GAP· $it") } }
                }
                Text(who, room, style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }) {
            stands.label?.let {
                Text(if (large) tr(it) else "· ${tr(it)}", style = Type.footnote, maxLines = 1,
                    color = if (stands.attention) Palette.attention else if (stands.failed) Palette.danger else Palette.secondary)
            }
            if (stands.waiting) ThinkingOrb(size = 13.dp, color = Palette.secondary)
            if (stands.attention) ThinkingOrb(ThinkingOrbState.Listening, 14.dp, Palette.warning)
            link.level?.let { HeldLevelMark(it) }
            if (page != null) Symbol("chevron.right", size = 10.dp, tint = Palette.tertiary)
            else if (inPlace != null) Symbol("chevron.down", Modifier.rotate(animateFloatAsState(if (shown) 180f else 0f, Motion.layout()).value), size = 10.dp, tint = Palette.tertiary)
        }
        Unfolding(shown && inPlace != null) {
            Column(Modifier.padding(top = Space.s10).conclusionSurface()) { MarkdownText(inPlace.orEmpty()) }
        }
    }
}

/** Those a capsule of several leads to, each with how it stands, and what it is about: two by name, three as faces alone, so
 *  the topic keeps its room, and of more how many have answered. What it is about gives way first, then the names. */
@Composable private fun SeveralAsked(all: List<Asked>, topic: String?, state: AppState, modifier: Modifier) {
    val (shown, more, answered) = all.several()
    FairRow(Space.s8, modifier) {
        for (one in shown) key(one.id) {
            val bot = state.bots.firstOrNull { it.id == one.bot }
            val named = all.size < 3 || bot == null
            Row(if (named) Modifier.share(RowShare.Even) else Modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                if (bot != null) BotAvatar(bot, state.bots, 18.dp)
                if (named) Text(one.name, Modifier.weight(1f, fill = false).goneWithoutRoom(), style = Type.footnote.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                AnswerMark(one.state)
            }
        }
        if (more > 0) Text("+$more · $answered/${all.size}", style = Type.footnote.monospacedDigit, color = Palette.secondary, maxLines = 1)
        topic?.let { Text("· $it", Modifier.share(RowShare.Rest).goneWithoutRoom(), style = Type.footnote, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
}

/** Rounds in a row that are over and brought nothing here (iOS `MoreRounds`): one line, which opens to their capsules. */
@Composable internal fun MoreRounds(owner: String, entries: List<Entry>, state: AppState, store: AppStore) {
    val count = entries.size
    val label = if (count == 1) tr("1 more round") else fill(tr("{count} more rounds"), "count" to count.toString())
    val collapse = if (count == 1) tr("Collapse 1 round") else fill(tr("Collapse {count} rounds"), "count" to count.toString())
    FoldLine(label, expandedLabel = collapse, onOpen = { Analytics.capture(AnalyticsEvent.ConversationUnfolded(FoldedRows.Talks, count)) }) {
        for (entry in entries) key(entry.id) { entry.conversationLink?.let { ConversationCapsuleRow(owner, entry, it, state, store) } }
    }
}

/** Whether text is so large that a line hasn't room for both what a row is about and how it stands (iOS
 *  `isAccessibilitySize`). */
@Composable private fun largeText() = LocalDensity.current.fontScale >= 1.5f

/** A line of what may be cut ([head], whose text takes the room it is given) and what never is ([rest]); [stacked], each
 *  on a line of its own. */
@Composable internal fun HeadAndRest(stacked: Boolean = largeText(), gap: Dp, modifier: Modifier, head: @Composable (Modifier) -> Unit, rest: @Composable () -> Unit) {
    val line = @Composable { of: Modifier, parts: @Composable RowScope.() -> Unit ->
        Row(of, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(gap), content = parts)
    }
    if (stacked) Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s2)) {
        line(Modifier) { head(Modifier.weight(1f, fill = false)) }
        line(Modifier) { rest() }
    } else line(modifier) { head(Modifier.weight(1f, fill = false)); rest() }
}

/** Between the capsule's words inside one text, as wide as the row's own gap (half an em). */
private const val GAP = "\u2002"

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
