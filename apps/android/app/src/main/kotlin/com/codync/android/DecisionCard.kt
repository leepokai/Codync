package com.codync.android

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.codync.android.core.DecisionStatus
import com.codync.android.core.Entry
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/** Selection and expiry come from the host, including answers made on another device.
 *  The last row sends the user's own words as an ordinary message, which the host takes as the answer. A thread's card
 *  says which task it comes from and has no row for own words: a typed message goes to the bot in the chat, and only
 *  a press answers the thread. An answer that waits for the running turn to end says so here ([Entry.answerWaits]), and a
 *  press on an option is in no queue: [sendNow] hands it over, off while it does ([sending]). */
@Composable internal fun DecisionCard(entry: Entry, answering: Boolean, respond: (String) -> Unit, reply: (String) -> Unit,
    sending: Boolean, sendNow: () -> Unit) {
    val d = entry.data
    val pending = entry.decisionStatus == DecisionStatus.Pending
    val choices = entry.choices
    val suggested = entry.recommended
    var chosen by remember(entry.id) { mutableStateOf<String?>(null) }
    var expanded by remember(entry.id) { mutableStateOf(false) }
    // Whether the clamped question hides lines: only then is there something to expand.
    var clamped by remember(entry.id) { mutableStateOf(false) }
    Column(Modifier.semantics { testTagsAsResourceId = true }
        .askingCard().animateContentSize(Motion.layoutSize).padding(vertical = Space.s16, horizontal = Space.s8)
        .testTag("decision-card"),
        verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        // The rows run 8dp wider than the question and outcome, so their numbers line up under the text.
        Row(Modifier.padding(horizontal = Space.s8), horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(entry.decisionQuestion(translator()), Modifier.weight(1f), style = Type.headline, color = Palette.text,
                maxLines = if (expanded) Int.MAX_VALUE else 4, onTextLayout = { if (!expanded) clamped = it.hasVisualOverflow })
            if (expanded || clamped) IconButton(if (expanded) "Collapse" else "Expand", if (expanded) "chevron.up" else "chevron.down",
                Modifier.testTag("decision-expand")) { expanded = !expanded }
        }
        if (pending) Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            choices.forEachIndexed { index, choice ->
                val (source, pressed) = rememberPress()
                Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(Radius.m))
                    .background(if (pressed) Palette.fieldStrong else Color.Transparent)
                    .clickable(source, null, enabled = !answering, role = Role.Button) { chosen = choice; respond(choice) }
                    .graphicsLayer { alpha = if (!answering || chosen == choice) 1f else 0.4f }
                    .padding(horizontal = Space.s8, vertical = Space.s4).testTag("decision-option-$index"),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                    RowNumber {
                        if (answering && chosen == choice) Spinner(12.dp)
                        else Text("${index + 1}", style = Type.caption.semibold.copy(fontFeatureSettings = "tnum"), color = Palette.secondary)
                    }
                    WordsRow(Modifier.weight(1f), gap = Space.s10, words = { Text(entry.decisionChoice(choice, translator()), style = if (suggested == index) Type.body.semibold else Type.body, color = Palette.text) }) {
                        if (suggested == index) Text(tr("Suggested"), style = Type.caption, color = Palette.tertiary)
                    }
                }
            }
            if (entry.takesOwnWords) OwnAnswer(enabled = !answering, reply)
        } else Row(Modifier.padding(horizontal = Space.s8), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
                Text(entry.decisionOutcome, Modifier.testTag("decision-outcome"), style = Type.caption.medium, color = Palette.secondary)
                if (entry.answerWaits) Text(tr("The bot reads it once this turn ends"), Modifier.testTag("decision-waits"),
                    style = Type.caption, color = Palette.tertiary)
            }
            if (entry.answerWaits) IconButton("Send now", "arrow.turn.down.right", Modifier.testTag("decision-send-now"),
                enabled = !sending, action = sendNow)
        }
        // Last on the card, under the answers or the outcome, as on the iPhone.
        WorkThreadLine(entry, Modifier.padding(horizontal = Space.s8))
    }
}

/** The last row: the user's own answer, sent with the keyboard's send key or the send button. A pencil marks it,
 *  not a number: a typed number only ever picks an option. */
@Composable private fun OwnAnswer(enabled: Boolean, reply: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    var typing by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val fill by animateColorAsState(if (typing) Palette.field else Color.Transparent, Motion.hover(), label = "own answer fill")
    val send = {
        if (text.isNotBlank()) { reply(text.trim()); text = ""; focus.clearFocus() }
    }
    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(RoundedRectangle(Radius.m))
        .background(fill)
        .graphicsLayer { alpha = if (enabled) 1f else 0.4f }
        .padding(horizontal = Space.s8, vertical = Space.s4),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        RowNumber { Symbol("pencil", size = 12.dp, tint = Palette.secondary) }
        PlainTextField(text, { text = it }, Modifier.weight(1f).onFocusChanged { typing = it.isFocused }.keepsKeyboard().testTag("decision-own"),
            prompt = "Something else", singleLine = true, imeAction = ImeAction.Send, enabled = enabled,
            actions = KeyboardActions(onSend = { send() }))
        if (text.isNotBlank()) IconButton("Send", "arrow.up", Modifier.testTag("decision-own-send"), enabled = enabled) { send() }
    }
}

/** The form of a card that asks (iOS `askingCard`): a choice, an approval, another computer's request. The widest it gets,
 *  on a tablet or an open foldable, grows with the text, so a line holds as many words at every text size. */
@Composable internal fun Modifier.askingCard(): Modifier = padding(end = Space.s40)
    .widthIn(max = 560.dp * LocalDensity.current.fontScale).clip(RoundedRectangle(Radius.xl)).background(Palette.bubbleAgent)

/** A row's number, or the own answer's pencil. TalkBack reads the row itself. The approval card's rows have it too. */
@Composable internal fun RowNumber(content: @Composable () -> Unit) {
    // It grows with the number in it.
    Box(Modifier.size(24.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)).clip(RoundedRectangle(Radius.xs)).background(Palette.field).clearAndSetSemantics {},
        contentAlignment = Alignment.Center) { content() }
}

/** The computer asks this card itself (a plan's): its choices, and its question up to the first blank line, are Codync's
 *  words, not a bot's. Of a message in the user's place, that its text is ([sentText]). */
internal val Entry.ours: Boolean get() = (data["ours"] as? JsonPrimitive)?.booleanOrNull == true

/** A choice card's question: the computer's own part ([ours]) in the app's language, a bot's words as it wrote them. */
internal fun Entry.decisionQuestion(translate: (String) -> String): String {
    val question = data.text("question").orEmpty()
    if (!ours) return question
    val asks = question.substringBefore("\n\n")
    return translate(asks) + question.removePrefix(asks)
}

/** A choice as its card shows it. */
internal fun Entry.decisionChoice(choice: String, translate: (String) -> String): String = if (ours) translate(choice) else choice

/** What a decided choice card says (iOS `EntryData.decisionOutcome`): the option picked, marked when the bot answered
 *  a thread's card for the user (`forUser`), or that it went unanswered. */
internal val Entry.decisionOutcome: String
    @Composable get() {
        if (decisionStatus != DecisionStatus.Answered) return if (data.askedAgain) tr("Asked again below") else tr("No answer — the bot moved on")
        val chosen = data.text("selected")?.let { decisionChoice(it, translator()) } ?: tr("Answered")
        return if (data["forUser"] is JsonObject) "$chosen · ${tr("Answered for you")}" else chosen
    }
