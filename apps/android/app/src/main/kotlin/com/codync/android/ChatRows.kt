package com.codync.android

import com.codync.android.core.switchNote
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
/** One row of a conversation, as iOS `ChatItem` builds them. */
internal sealed interface ChatItem {
    val id: String
    data class Separator(override val id: String, val at: Long) : ChatItem
    /** [runs]: how many of one routine's runs in a row the line stands for; [entry] is then the latest. */
    data class Message(override val id: String, val entry: Entry, val groupStart: Boolean, val runs: Int = 1) : ChatItem
    data class Pending(override val id: String, val send: PendingSend, val groupStart: Boolean) : ChatItem
    /** One round of a conversation, or work handed out, as its capsule. */
    data class Conversation(override val id: String, val entry: Entry, val link: ConversationLink) : ChatItem
    /** Talks in a row that are over and brought nothing here, as one line. */
    data class Talks(override val id: String, val entries: List<Entry>) : ChatItem
    /** What led to the answer above it, as one line. */
    data class Steps(override val id: String, val entries: List<Entry>) : ChatItem
    /** Settled approvals with nothing between them, as one line. */
    data class Requests(override val id: String, val entries: List<Entry>) : ChatItem
}

/** The row to bring into view for [target], a row's id or its message's entry id (a user row is keyed by its nonce); null for none. */
internal fun List<ChatItem>.rowOf(target: String?): Int? =
    if (target == null) null else indexOfFirst { row ->
        row.id == target || (row is ChatItem.Message && row.entry.id == target) ||
            (row is ChatItem.Talks && row.entries.any { it.id == target }) ||
            (row is ChatItem.Requests && row.entries.any { it.id == target })
    }.takeIf { it >= 0 }

private const val HOUR_MS = 3_600_000L

/** Chat-visible entries plus time separators (gaps over an hour) and author grouping. Talks in a row that brought
 *  nothing here fold into one line, so do settled approvals with nothing between them, and one routine's runs in a row,
 *  however far apart: that line stands where its latest run would, with that run's separator before it. While the bot is
 *  [busy], queued messages wait above the composer instead ([queuedMessages]); the send each came from doesn't show again
 *  either. The entry [lastId] (the card a thread waits on) is the last of the entries, wherever it came. [steps]
 *  ([stepsByAnswer]): what led to an answer, as a line under it. */
internal fun chatItems(entries: List<Entry>, pending: List<PendingSend>, busy: Boolean = false, lastId: String? = null,
    steps: Map<String, List<Entry>> = emptyMap()): List<ChatItem> {
    val out = mutableListOf<ChatItem>()
    var last: Long? = null
    var author: String? = null
    // What came before the routine line at the end of `out`, for its separator.
    var beforeLine: Long? = null
    val shown = entries.filterNot { busy && it.isQueued || it.isUndelivered }
    val slots: List<Pair<Long, Any>> = shown.map { it.createdAt to it } +
        pending.filter { send -> entries.none { it.clientNonce == send.nonce } }.map { it.createdAt to it }
    // [lastId] goes after every entry, at the latest one's moment: a send on its way still comes after it.
    val lastAt = shown.maxOfOrNull { it.createdAt } ?: 0
    val isLast = { slot: Any -> lastId != null && (slot as? Entry)?.id == lastId }
    for ((at, slot) in slots.sortedWith(compareBy({ (at, slot) -> if (isLast(slot)) lastAt else at }, { (_, slot) -> isLast(slot) }))) {
        val id = when (slot) { is Entry -> slot.clientNonce?.takeIf { slot.kind == "user" && it.isNotEmpty() }?.let { "user-$it" } ?: slot.id
            else -> "user-" + (slot as PendingSend).nonce }
        val previous = out.lastOrNull() as? ChatItem.Message
        if (slot is Entry && previous != null && slot.routineRun != null && previous.entry.routineRun == slot.routineRun) {
            out[out.lastIndex] = previous.copy(entry = slot, runs = previous.runs + 1)
            val before = out.getOrNull(out.lastIndex - 1)
            if (before is ChatItem.Separator) out[out.lastIndex - 1] = before.copy(at = at)
            else if (beforeLine.let { it == null || at - it > HOUR_MS }) out.add(out.lastIndex, ChatItem.Separator("sep-${previous.id}", at))
            last = at
            continue
        }
        if ((slot as? Entry)?.routineRun != null) beforeLine = last
        val link = (slot as? Entry)?.conversationLink
        val talks = out.lastOrNull() as? ChatItem.Talks
        if (slot is Entry && talks != null && link?.foldsAway == true) {
            out[out.lastIndex] = talks.copy(entries = talks.entries + slot)
            last = at
            continue
        }
        val asked = when (val item = out.lastOrNull()) {
            is ChatItem.Requests -> item.entries
            is ChatItem.Message -> listOf(item.entry).filter(Entry::isSettledRequest)
            else -> emptyList()
        }
        if (slot is Entry && slot.isSettledRequest && asked.isNotEmpty() && at - (last ?: at) <= HOUR_MS) {
            out[out.lastIndex] = ChatItem.Requests(out.last().id, asked + slot)
            last = at
            continue
        }
        if (last == null || at - last > HOUR_MS) { out += ChatItem.Separator("sep-$id", at); author = null }
        last = at
        if (slot is Entry && link != null) {
            out += if (link.foldsAway) ChatItem.Talks(id, listOf(slot)) else ChatItem.Conversation(id, slot, link)
            author = null
            continue
        }
        when (slot) {
            is Entry -> {
                val who = when (slot.kind) { "user" -> "user"; "agent" -> slot.speaker; else -> slot.kind }
                out += ChatItem.Message(id, slot, who != author)
                author = if (who == "user" || slot.kind == "agent") who else null
                steps[slot.id]?.let { out += ChatItem.Steps("steps-$id", it) }
            }
            is PendingSend -> { out += ChatItem.Pending(id, slot, author != "user"); author = "user" }
        }
    }
    return out
}

/** Who says a bot's message and to whom, which the head of a run of messages says ([MessageHead]). */
private val Entry.speaker: String get() =
    (listOf("agent", data.text("author").orEmpty(), askingThread?.taskId.orEmpty(), fromChat) + asked.map { it.id }).joinToString(":")

/** The text find searches (iOS `ChatView.findable`): each message's own words, not separators or notices. */
internal fun findable(items: List<ChatItem>): List<Pair<String, String>> =
    items.mapNotNull { item -> (item as? ChatItem.Message)?.takeIf { it.entry.kind == "user" || it.entry.kind == "agent" }?.let { it.id to it.entry.text } }

/** A chat's time separator: Today 3:27 AM. */
@Composable internal fun TimeSeparator(at: Long) {
    Text(appFormat().separator(at), Modifier.fillMaxWidth().padding(top = Space.s16, bottom = Space.s6), style = Type.footnote,
        color = Palette.tertiary, textAlign = TextAlign.Center)
}

/** One chat-visible entry, with what can be done to it. `reply` quotes it in the composer, and `selectText` opens its text
 *  to select a part of it; `openSettings` opens a bot's settings; `openArtifact` opens an artifact card's artifact. */
@Composable internal fun ChatRow(entry: Entry, groupStart: Boolean, chat: Bot?, state: AppState, store: AppStore,
    reply: (() -> Unit)?, selectText: () -> Unit, connect: ConnectionRequestActions, openSettings: ((Bot) -> Unit)?,
    openArtifact: (OpenArtifact) -> Unit, openQuote: ((String) -> Unit)? = null, rewind: (() -> Unit)? = null,
    openGroupTask: ((GroupTask) -> Unit)? = null, openAsker: ((String, String) -> Unit)? = null) {
    val group = chat?.kind == "group"
    when (entry.kind) {
        "user" -> Column(Modifier.fillMaxWidth().padding(top = if (groupStart) Space.s12 else Space.s4).animateContentSize(Motion.layoutSize),
            horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            if (chat?.conversation != null) Text(appFormat().clock(entry.createdAt), style = Type.caption, color = Palette.secondary)
            entry.data.text("fromComputer")?.let { Text(fill(tr("From {computer}"), "computer" to it), style = Type.caption, color = Palette.secondary) }
            UserBubble(entry, state, store, reply, selectText, openQuote, rewind)
            ReactionsRow(entry, state, store)
        }
        "agent" -> Column(Modifier.fillMaxWidth().padding(top = if (groupStart) Space.s12 else Space.s4).animateContentSize(Motion.layoutSize),
            verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            if (group && groupStart) MessageHead(entry, chat, state, openAsker)
            AgentBubble(entry, state, store, reply, selectText, openArtifact, openQuote, openGroupTask.takeIf { group })
            Box(Modifier.padding(start = if (group) AUTHOR_FACE + Space.s8 else 0.dp)) { ReactionsRow(entry, state, store) }
        }
        "permission" -> Column(Modifier.padding(top = if (entry.isSettledRequest) Space.s4 else Space.s12), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            if (group) AuthorLabel(entry.data.text("author"), state, from = entry.askingThread, owned = chat.hasTwoBots, openAsker = openAsker)
            PermissionCard(entry, state.hostName, answering = "permission:" + entry.id in state.busy) {
                store.respond(entry, it)
            }
        }
        else -> if (entry.isDecision) Box(Modifier.padding(top = Space.s12)) {
            DecisionCard(entry, answering = "decision:" + entry.id in state.busy, respond = { store.decide(entry, it) },
                reply = LocalInThread.current?.reply ?: { store.sendText(entry.botId, it) },
                sending = queuedKey(entry) in state.busy, sendNow = { store.steer(entry) })
        } else if (entry.data["connectionRequest"] is JsonObject) Box(Modifier.padding(top = Space.s12)) {
            ConnectionRequestCard(entry, state, store, connect.openApp, connect.install)
        } else if (entry.round != null) entry.round?.let { RoundDivider(it) }
        else if (entry.conclusion != null) entry.conclusion?.let { ConclusionCardView(it, Modifier.padding(top = Space.s10)) }
        else if (entry.data["newSession"]?.jsonPrimitive?.booleanOrNull == true) Box(Modifier.padding(top = Space.s10)) {
            SessionDivider(entry.text)
        } else if (entry.data["agentSwitch"] is JsonObject) Box(Modifier.padding(top = Space.s10)) {
            val change = entry.data["agentSwitch"] as JsonObject
            val note = change.switchNote(translator(), appFormat()::clock)
            if (change["manual"]?.jsonPrimitive?.booleanOrNull == true || note != null) SwitchDivider(change, state, note)
            else AgentSwitchLine(tr(entry.text), change.text("carried"))
        } else if (entry.data["handoff"] is JsonObject) Box(Modifier.padding(top = Space.s10)) {
            // A fresh conversation starts at the left, as on the iPhone.
            HandoffCardRow(entry, entry.data["handoff"] as JsonObject, state, store)
        } else if (entry.projectSettingsProject != null) Box(Modifier.padding(top = Space.s10)) {
            // An offer to use the default project's agent settings, answered for the chat's own bot.
            val bot = state.bots.firstOrNull { it.id == entry.botId }
            ProjectSettingsNotice(entry, projectSettingsOffer(entry, bot), busy = bot != null && projectSettingsKey(bot) in state.busy) { on ->
                bot?.let { store.setProjectSettings(it, on, fromOffer = true) }
            }
        } else Box(Modifier.padding(top = Space.s10)) {
            // In a group, the member whose agent failed.
            val owner = noticeOwner(state.bots, entry.data.text("author") ?: entry.botId, chat)
            NoticeRow(entry, openSettings?.let { add -> owner?.let { { add(it) } } }, continuing = "continue:" + entry.id in state.busy,
                resendCancel = ResendCancel(cancelResendKey(entry.botId) in state.busy) { store.cancelResend(entry.botId) }) { store.continueChain(entry) }
        }
    }
}

/** A thread's own id isn't in the bot list. Its settings belong to the parent chat. */
internal fun noticeOwner(bots: List<Bot>, author: String, chat: Bot?): Bot? =
    bots.firstOrNull { it.id == author && it.kind != "group" } ?: chat?.takeUnless { it.kind == "group" }

/** What a connection request in the chat opens. */
internal class ConnectionRequestActions(val openApp: (String, ComposioApp) -> Unit, val install: (String, MarketConnector) -> Unit)

/** A bot's name; [fallback] for one that isn't this computer's (a bot on another computer), and one of a group that left it
 *  goes by its address. None for a deleted bot. */
internal fun AppState.authorName(id: String?, fallback: String? = null): String? =
    bots.side(id)?.name ?: fallback ?: id?.takeIf { '@' in it }

internal val AUTHOR_FACE = 26.dp

/** Who wrote a message: their avatar and name in their color, or [name] for a bot on another computer. A thread ([from])
 *  is named by its title under its bot's avatar, with its bot's name after it where [owned]: a page with two bots'. */
@Composable internal fun AuthorLabel(botId: String?, state: AppState, name: String? = null, from: AskingThread? = null,
    owned: Boolean = true, openAsker: ((String, String) -> Unit)? = null) {
    val bot = state.bots.side(botId) ?: state.bots.firstOrNull { it.id == from?.botId }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        if (bot != null) CharacterAvatar(bot.avatarShape, bot.avatarColor, AUTHOR_FACE, customImage = bot.customIcon?.dataUrl, customTinted = bot.customIcon?.tinted == true)
        val color = bot.nameColor()
        val title = from?.title
        if (title != null) ThreadName(title, from, bot?.name.takeIf { owned }, color, state, openAsker)
        else {
            Text(state.authorName(bot?.id ?: botId, name) ?: tr("A deleted bot"), style = Type.subheadline.medium, color = color, maxLines = 1)
            // Its title is hidden: words that say nothing of it.
            if (from != null) Text(from.source(translator()), Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A name's ink: its bot's color, quiet for one that isn't on this computer. */
@Composable internal fun Bot?.nameColor() = this?.let { AvatarPalette.tint(it.avatarColor) } ?: Palette.secondary

/** Over a bot's message in a group and on a conversation's page (iOS `MessageHead`): who wrote it, whom it asks, each with how
 *  its answer stands until it is there, and when. */
@Composable private fun MessageHead(entry: Entry, chat: Bot, state: AppState, openAsker: ((String, String) -> Unit)?) {
    val author = entry.data.text("author")
    val asked = chat.askedBy(entry)
    val who = @Composable {
        // The other side of a conversation may not be a bot of this computer.
        AuthorLabel(author, state, chat.conversation?.peer?.takeIf { it.id == author }?.name, entry.askingThread, chat.hasTwoBots, openAsker)
    }
    val rest = @Composable {
        if (entry.fromChat) Text(tr("From main chat"), style = Type.caption, color = Palette.tertiary)
        Text(appFormat().clock(entry.createdAt), style = Type.caption, color = Palette.secondary, maxLines = 1)
    }
    if (asked.isEmpty() && !entry.fromChat) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        Box(Modifier.weight(1f, fill = false)) { who() }
        rest()
    } else FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s4), itemVerticalAlignment = Alignment.CenterVertically) {
        who()
        if (asked.isNotEmpty()) Text("\u2192", style = Type.subheadline, color = Palette.tertiary)
        for (one in asked) key(one.id) {
            val bot = state.bots.side(one.bot)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                if (bot != null) BotAvatar(bot, state.bots, 18.dp, animated = false)
                Text(one.name.ifEmpty { tr("A deleted bot") }, Modifier.weight(1f, fill = false), style = Type.subheadline.medium, color = bot.nameColor(), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (one.state != RoundState.Answered) AnswerMark(one.state)
            }
        }
        rest()
    }
}

/** What led to the answer above it, as one line that opens in place (iOS `StepsLine`). */
@Composable internal fun StepsLine(steps: List<Entry>) {
    val count = steps.size
    // In line with the words of the bubble above it.
    Box(Modifier.padding(start = Space.s16)) {
        FoldLine(if (count == 1) tr("1 step") else fill(tr("{count} steps"), "count" to count.toString()), leading = true,
            onOpen = { Analytics.capture(AnalyticsEvent.ConversationUnfolded(FoldedRows.Steps, count)) }) {
            Column(Modifier.fillMaxWidth().padding(end = Space.s40, bottom = Space.s4), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                for ((entry, depth) in nestedSteps(steps)) key(entry.id) { Box(Modifier.nested(depth)) { StepRow(entry) } }
            }
        }
    }
}

internal val Entry.reactions: List<String> get() = (data["reactions"] as? JsonArray)?.map { it.jsonPrimitive.content }.orEmpty()

internal val Entry.attachments: List<Attachment> get() = data["attachments"]?.jsonArray?.map { WireJson.decodeFromJsonElement<Attachment>(it) }.orEmpty()

/** A message in the user's place as its bubble shows it: the computer's own sentence ([ours], a connection's setup is done)
 *  in the app's language, what someone wrote as it is. */
internal fun Entry.sentText(translate: (String) -> String): String = if (ours) translate(text) else text

@Composable private fun UserBubble(entry: Entry, state: AppState, store: AppStore, reply: (() -> Unit)?, selectText: (() -> Unit)?,
    openQuote: ((String) -> Unit)?, rewind: (() -> Unit)?) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val attachments = entry.attachments
    val menu = MessageMenu.of(entry, store, reply, selectText, rewind)
    Column(Modifier.fillMaxWidth().padding(start = Space.s40), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        if (attachments.isNotEmpty()) AttachmentList(attachments, entry.botId, menu, state, store)
        val quote = entry.replyTo
        val text = entry.sentText(translator())
        val owner = state.bots.firstOrNull { it.id == entry.botId }
        val marks = sentCommands(entry, owner, state, inThread = false)
        // A command with no bot to read it from shows as text: counted once per message, so a later version shows whether it still happens.
        LaunchedEffect(entry.id) {
            if (entry.text.startsWith("/") && owner == null && unresolvedReported.add(entry.id)) Analytics.capture(AnalyticsEvent.CommandBubbleUnresolved)
        }
        if (text.isNotEmpty() || quote != null) Box(Modifier.clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleUser)
            .contextActions(reactions = menu.reactions, onClick = { focus.clearFocus() }, preview = { SelectionContainer { UserText(text, quote) } }) {
                menu.textItems(textCopyItem(context, text))
            }) { UserText(text, quote, openQuote, marks) { agentRegistry(state, it) } }
        SendStatusLine(entry.status)
    }
}

/** [marks]: the commands [text] names where they act ([SlashCommands.marks]), drawn inline in its words. */
@Composable private fun UserText(text: String, quote: ReplyQuote? = null, openQuote: ((String) -> Unit)? = null,
    marks: List<CommandMark> = emptyList(), agentRegistry: (String) -> String = { it }) {
    Column(Modifier.background(Palette.bubbleUser).padding(horizontal = Space.s16, vertical = Space.s10), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        if (quote != null) QuoteLine(quote.text, open = openQuote?.let { open -> { open(quote.id) } })
        if (text.isNotEmpty()) CapsuleWords(text, marks, agentRegistry)
    }
}

/** Whether the user wrote it themselves, not the host or an outside app: only there does a skill later in the text count (host `market::Words`). */
private val Entry.userWrote: Boolean get() = data["from"]?.jsonPrimitive?.content != "host" && data["mcp"] == null

/** The message a reply quotes, as its first line without Markdown markers: in its bubble, and in the composer while replying.
 *  With [open] (in a bubble), a tap brings the quoted message into view. */
@Composable internal fun QuoteLine(text: String, modifier: Modifier = Modifier, open: (() -> Unit)? = null) {
    val tap = if (open == null) Modifier else Modifier.clickable(role = Role.Button, onClickLabel = tr("Show the quoted message"), onClick = open)
    Row(modifier.then(tap).semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Symbol("text.bubble", size = 14.dp, tint = Palette.secondary)
        Text("“${messagePreview(text)}”", style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable private fun SendStatusLine(status: String?) {
    val text = when (status) {
        "sending" -> "Sending…"
        "cancelled" -> "Not sent — stopped"
        "delivering" -> "Delivered to the computer"
        else -> null
    }
    if (text != null) Text(tr(text), style = Type.caption2, color = Palette.tertiary)
}

/**
 * A message of a thread's own transcript ([ThreadChat]): the chat's bubble with Copy and Select Text in its menu, under the
 * user's files. Those entries are the thread's, never the chat's, so the chat's reactions and replies don't reach them.
 */
/** [rewind]: Rewind to here, on a message of the user's in a thread they can write to. */
/**
 * A user message's commands as its bubble draws them: a message that starts with a command leads with its capsule, as the
 * composer showed it; a skill later on is set off in the text. [bot]'s commands count ([inThread]: as its threads offer them; a
 * thread's entry carries the thread's id, not its bot's).
 */
internal fun sentCommands(entry: Entry, bot: Bot?, state: AppState, inThread: Boolean): List<CommandMark> {
    val commands = if ('/' in entry.text && bot != null) SlashCommands.all(bot, state, inThread) else emptyList()
    return SlashCommands.marks(entry.text, commands, later = entry.userWrote)
}

/** The messages [AnalyticsEvent.CommandBubbleUnresolved] was sent for this run: a row comes back as it scrolls into view. */
private val unresolvedReported = mutableSetOf<String>()

/** Loads the computer's skills, which a skill's capsule names (a box's and a sent bubble's), once it is reachable (iOS `readsInstalledSkills`). */
@Composable internal fun ReadsInstalledSkills(state: AppState, store: AppStore) {
    val online = state.actualConnection is LinkState.Ready
    LaunchedEffect(online) { if (online && state.plugins == null) store.refreshPlugins() }
}

/** A thread's own message: the user's as the chat's bubble, its commands drawn as [bot]'s threads offer them ([sentCommands]). */
@Composable internal fun PlainMessageRow(entry: Entry, bot: Bot, state: AppState, store: AppStore, selectText: () -> Unit, rewind: (() -> Unit)? = null) {
    val context = LocalContext.current
    val user = entry.kind == "user"
    val menu = { MessageMenu(reactions = null, reply = null, selectText.takeIf { MessageMenu.offersSelectText(entry) }, rewind).textItems(textCopyItem(context, entry.text)) }
    Column(Modifier.fillMaxWidth().padding(start = if (user) Space.s40 else 0.dp, end = if (user) 0.dp else Space.s40),
        horizontalAlignment = if (user) Alignment.End else Alignment.Start, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        if (user) {
            val attachments = entry.attachments
            if (attachments.isNotEmpty()) AttachmentList(attachments, entry.botId, MessageMenu.copyOnly, state, store)
            val marks = sentCommands(entry, bot, state, inThread = true)
            if (entry.text.isNotEmpty()) Box(Modifier.clip(RoundedRectangle(Radius.bubble)).contextActions(items = menu)) {
                UserText(entry.text, marks = marks) { agentRegistry(state, it) }
            }
            SendStatusLine(entry.status)
        } else Box(Modifier.clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleAgent)
            .contextActions(preview = { AgentText(entry.text, selectable = true) }, items = menu)) { AgentText(entry.text, selectable = false) }
    }
}

/** A message this phone is still delivering: the same bubble, with how far it got. A failed one goes again ([retry]) or is dropped ([discard]): the chat's own sends unless said. */
@Composable internal fun PendingBubble(send: PendingSend, groupStart: Boolean, state: AppState, store: AppStore,
    retry: () -> Unit = { store.retry(send) }, discard: () -> Unit = { store.discard(send) }) {
    val context = LocalContext.current
    // A message that didn't go is deleted from its long-press menu, not from a button under it.
    val delete = { listOfNotNull(MenuItem("Delete", icon = "trash", destructive = true, action = discard).takeIf { send.status == SendStatus.Failed }) }
    val menu = { listOfNotNull(textCopyItem(context, send.text).takeIf { send.text.isNotEmpty() }) + delete() }
    Column(Modifier.fillMaxWidth().padding(top = if (groupStart) Space.s12 else Space.s4).padding(start = Space.s40),
        horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        for (file in send.files) Text(file.name + " · " + tr(formatBytes(file.size)), Modifier.clip(RoundedRectangle(Radius.l))
            .contextActions(enabled = send.status == SendStatus.Failed) { listOf(nameCopyItem(context, file.name)) + delete() }
            .background(Palette.surface).padding(horizontal = Space.s12, vertical = Space.s8), style = Type.footnote, color = Palette.text)
        if (send.text.isNotEmpty() || send.replyTo != null) Box(Modifier.clip(RoundedRectangle(Radius.bubble)).contextActions(items = menu)) {
            UserText(send.text, send.replyTo)
        }
        when (send.status) {
            SendStatus.Sending -> Text(state.uploadProgress[send.nonce]?.let { fill(tr("Uploading files · {percent}%"), "percent" to "$it") } ?: tr("Sending…"),
                style = Type.caption2, color = Palette.tertiary)
            SendStatus.Delivering -> Text(tr("Delivered to the computer"), style = Type.caption2, color = Palette.tertiary)
            SendStatus.Waiting, SendStatus.Held -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                val cancel = tr("Don't send")
                Text(tr("Waiting for the computer to come online"), Modifier.weight(1f, fill = false), style = Type.caption2, color = Palette.tertiary,
                    textAlign = TextAlign.End)
                Box(Modifier.clickable(role = Role.Button) { store.cancelQueued(send) }.semantics { contentDescription = cancel }) {
                    Symbol("xmark.circle", size = 14.dp, tint = Palette.tertiary)
                }
            }
            SendStatus.Failed -> FailedSendLine(send.error ?: "Failed to send", retry)
        }
    }
}

@Composable private fun AgentBubble(entry: Entry, state: AppState, store: AppStore, reply: (() -> Unit)?,
    selectText: (() -> Unit)?, openArtifact: (OpenArtifact) -> Unit, openQuote: ((String) -> Unit)?, openGroupTask: ((GroupTask) -> Unit)?) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val files = entry.files
    val artifact = entry.artifact
    val voiceNote = entry.voiceNote
    val groupTask = entry.groupTask
    val menu = MessageMenu.of(entry, store, reply, selectText)
    val textMenu = { menu.textItems(textCopyItem(context, entry.text)) }
    Column(Modifier.fillMaxWidth().padding(end = Space.s40), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        // The message the bot answers (`reply_to`), above its bubble.
        entry.replyTo?.let { quote -> QuoteLine(quote.text, Modifier.padding(horizontal = Space.s16), open = openQuote?.let { open -> { open(quote.id) } }) }
        // An artifact card or a message with files is that: the text is only the computer's fallback. A voice note
        // instead plays inside its bubble, over the message it captions.
        if (artifact != null) ArtifactCardView(artifact, entry.botId, state, store, Modifier.contextActions(reactions = menu.reactions,
            onClick = { focus.clearFocus(); openArtifact(OpenArtifact(entry.botId, artifact.id, artifact.title, entry.id)) }, items = textMenu))
        else if (voiceNote != null) {
            val player = rememberSharedAudio(entry, voiceNote, store)
            val download = state.fileDownloads[voiceNote.id]
            val busy = download is FileDownloadState.Downloading
            val save = { store.toggleFile(entry.id, entry.botId, voiceNote) }
            // Its Download follows Copy, as on desktop and iPhone.
            Box(Modifier.clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleAgent)
                .contextActions(reactions = menu.reactions, onClick = { focus.clearFocus() },
                    preview = { VoiceNoteMessage(entry.text, voiceNote, player, download, save, selectable = true) },
                    items = { menu.textItems(textCopyItem(context, entry.text),
                        listOf(downloadItem(busy, save)) + shareItems(busy) { store.shareFile(entry.id, entry.botId, voiceNote) }) })) {
                VoiceNoteMessage(entry.text, voiceNote, player, download, save, selectable = false)
            }
        }
        // Each card holds its own menu: a picture's copies the picture.
        else if (files.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            for (file in files) FileDownloadCard(entry, file, menu, state, store)
        } else if (openGroupTask != null && groupTask != null) {
            val (head, summary) = groupTaskLines(groupTask, translator())
            Box(Modifier.clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleAgent)
                .contextActions(reactions = menu.reactions, onClick = { focus.clearFocus(); openGroupTask(groupTask) },
                    preview = { GroupTaskMessage(head, summary) }, items = textMenu)) {
                GroupTaskMessage(head, summary)
            }
        } else if (entry.text.isNotEmpty()) Box(Modifier.clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleAgent)
            .contextActions(reactions = menu.reactions, onClick = { focus.clearFocus() }, preview = { AgentText(entry.text, selectable = true) }, items = textMenu)) {
            AgentText(entry.text, selectable = false, foldable = entry.data["foldable"] == JsonPrimitive(true))
        }
        WorkThreadLine(entry, Modifier.padding(start = Space.s4))
    }
}

/** A member's line in a group about a task it started there ([GroupTask]): how the task stands, and what it reported under it. */
@Composable private fun GroupTaskMessage(head: String, summary: String?) {
    Column(Modifier.background(Palette.bubbleAgent).padding(horizontal = Space.s16, vertical = Space.s10), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Symbol("checklist", size = 15.dp, tint = Palette.text)
            Text(head, style = Type.body, color = Palette.text)
        }
        if (summary != null) Text(summary, style = Type.body, color = Palette.secondary)
    }
}

/**
 * A reply carrying a voice note, as a messaging app shows one with a caption: the player at the top of its bubble,
 * the message under it. The player row is one element — "Voice note, <caption>" — with the card's play and download
 * actions; download has no button here, the bubble's menu and those actions carry it.
 */
@Composable private fun VoiceNoteMessage(text: String, file: SharedFile, audio: SharedAudio, download: FileDownloadState?,
    save: () -> Unit, selectable: Boolean) {
    val scope = rememberCoroutineScope()
    val translate = translator()
    val busy = download is FileDownloadState.Downloading
    val caption = detail(file, download, audio, translate)
    val play = { scope.launch { audio.toggle() }; Unit }
    Column(Modifier.background(Palette.bubbleAgent).padding(horizontal = Space.s16, vertical = Space.s10),
        verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(Modifier.fillMaxWidth().clearAndSetSemantics {
            contentDescription = "${translate("Voice note")}, $caption"
            audioSeek(audio)
            customActions = listOf(
                CustomAccessibilityAction(translate(if (audio.phase == AudioPhase.Playing) "Pause" else "Play")) { play(); true },
                CustomAccessibilityAction(translate(if (busy) "Cancel download" else "Download")) { save(); true })
            onClick(label = translate(if (audio.phase == AudioPhase.Playing) "Pause" else "Play")) { play(); true }
        }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
            SharedAudioButton(audio, play)
            if (audio.duration > 0.0) AudioProgress(audio, Modifier.weight(1f))
            // Steady digits, so the bar's end doesn't move as the clock runs.
            Text(caption, style = Type.caption2.copy(fontFeatureSettings = "tnum"),
                color = if (audio.phase == AudioPhase.Failed) Palette.danger else Palette.secondary)
        }
        if (text.isNotEmpty()) MarkdownText(text, selectable)
    }
}

/**
 * A reply. Holding it opens its menu over a lifted copy, as on iOS, so only that copy is `selectable`:
 * text selection takes the same long press. A `foldable` one (long, between bots) folds inside its bubble.
 */
@Composable private fun AgentText(text: String, selectable: Boolean, foldable: Boolean = false) {
    var unfolded by remember { mutableStateOf(false) }
    val words = @Composable { MarkdownText(text, selectable) }
    Box(Modifier.background(Palette.bubbleAgent).padding(horizontal = Space.s16, vertical = Space.s10)) {
        if (foldable) MessageFold(unfolded, toggle = { unfolded = !unfolded }, content = words) else words()
    }
}

/** A message's reactions: the user's (tapping one takes it back), then the bots', each emoji with the avatars of the
 *  bots that chose it. */
@Composable private fun ReactionsRow(entry: Entry, state: AppState, store: AppStore) {
    val mine = entry.reactions
    val theirs = entry.botReactions.mapValues { (_, ids) -> ids.mapNotNull(state.bots::side) }
        .filterValues { it.isNotEmpty() }
    if (mine.isEmpty() && theirs.isEmpty()) return
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s4), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        for (emoji in mine) {
            val (source, pressed) = rememberPress()
            val label = fill(tr("Remove reaction {emoji}"), "emoji" to emoji)
            Text(emoji, Modifier.pressScale(pressed).clip(Capsule()).background(Palette.surface)
                .clickable(source, null, role = Role.Button) { store.command("react", body("entryId" to entry.id, "emoji" to emoji), "react:" + entry.id) }
                .semantics { contentDescription = label }
                .padding(horizontal = Space.s8, vertical = Space.s4), style = Type.subheadline)
        }
        for ((emoji, bots) in theirs) {
            val label = fill(tr("{names} reacted {emoji}"), "names" to bots.joinToString { it.name }, "emoji" to emoji)
            Row(Modifier.clip(Capsule()).background(Palette.surface)
                .clearAndSetSemantics { contentDescription = label }
                .padding(horizontal = Space.s8, vertical = Space.s4), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                Text(emoji, style = Type.subheadline)
                Row(horizontalArrangement = Arrangement.spacedBy(-Space.s4)) {
                    for (bot in bots.take(3)) CharacterAvatar(bot.avatarShape, bot.avatarColor, 16.dp, customImage = bot.customIcon?.dataUrl, customTinted = bot.customIcon?.tinted == true)
                }
            }
        }
    }
}

/** The bots' reactions by emoji, in the order each first appeared: each emoji with the bots that chose it. */
internal val Entry.botReactions: Map<String, List<String>> get() =
    (data["botReactions"] as? JsonArray).orEmpty().mapNotNull { it as? JsonObject }
        .groupBy({ it["emoji"]?.jsonPrimitive?.contentOrNull.orEmpty() }, { it["bot"]?.jsonPrimitive?.contentOrNull.orEmpty() })

/** A routine's line in the main chat: tapping it opens Routines on that routine; a failed run the user can run again
 *  has a retry button. [runs] runs in a row share one line. */
@Composable internal fun RoutineNotice(entry: Entry, runs: Int, retrying: Boolean, retry: () -> Unit, open: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8, Alignment.CenterHorizontally)) {
        Row(Modifier.plainButton(action = {
            Analytics.capture(AnalyticsEvent.RoutineNoticeOpened(runs))
            open()
        }).padding(vertical = Space.s10), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Symbol("clock.arrow.circlepath", size = 15.dp, tint = Palette.secondary)
            Text(tr(entry.text.ifEmpty { "Routine" }), Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary)
            if (runs > 1) Text("($runs)", style = Type.footnote.monospacedDigit, color = Palette.tertiary)
        }
        if (entry.data["retry"]?.jsonPrimitive?.booleanOrNull == true) {
            if (retrying) Spinner(14.dp)
            else IconButton("Try again", "arrow.clockwise", action = retry)
        }
    }
}

/** Where the user started a new session: the messages above it stay in sight, but the agent heard none of them (iOS
 *  `SessionDivider`). */
@Composable private fun SessionDivider(text: String) {
    Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, horizontalArrangement = Arrangement.spacedBy(Space.s10),
        verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(1.dp).background(Palette.border))
        Text(tr(text), style = Type.footnote, color = Palette.tertiary)
        Box(Modifier.weight(1f).height(1.dp).background(Palette.border))
    }
}

/** Cancel on a turn waiting for a usage limit to reset: [busy] while it's under way. */
private class ResendCancel(val busy: Boolean, val cancel: () -> Unit)

/** A line from the computer. `openSettings`, on a failure its bot's settings fix (a fallback to add, its sandbox), opens them; `continueChain`, on a
 *  chain paused near its usage limit, lets it go on; a turn waiting for a usage limit to reset says when it goes out again,
 *  with Cancel ([resendCancel]), and after that whether it did. */
@Composable private fun NoticeRow(entry: Entry, openSettings: (() -> Unit)?, continuing: Boolean, resendCancel: ResendCancel, continueChain: () -> Unit) {
    val resend = entry.resend
    val modelFallback = entry.modelFallback
    val text = tr(entry.text)
    val length = callLength(entry)
    when {
        length.isNotEmpty() -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            Symbol("waveform", size = 15.dp, tint = Palette.secondary)
            Spacer(Modifier.width(Space.s6))
            Text(text + length, style = Type.footnote.monospacedDigit, color = Palette.secondary)
        }
        entry.data.text("style") == "error" -> Row(Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m))
            .background(Palette.dangerTint).padding(Space.s12), horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Symbol("exclamationmark.triangle.fill", size = 16.dp, tint = Palette.danger)
            Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
                SelectionContainer { Text(tr(text), style = Type.footnote, color = Palette.text) }
                WorkThreadLine(entry)
                resend?.let { ResendLine(it, resendCancel) }
                if (openSettings != null && entry.data["addFallback"]?.jsonPrimitive?.booleanOrNull == true) SecondaryButton("Add a fallback", action = openSettings)
                if (openSettings != null && entry.data["sandboxSettings"]?.jsonPrimitive?.booleanOrNull == true) SecondaryButton("Open Sandbox settings", action = openSettings)
            }
        }
        modelFallback != null -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            Symbol("arrow.turn.down.right", size = 13.dp, tint = Palette.secondary)
            Spacer(Modifier.width(Space.s6))
            Text(modelFallback.phrase.let { fill(tr(it.key), it.values) }, style = Type.footnote, color = Palette.secondary)
        }
        entry.data["continueChain"]?.jsonPrimitive?.booleanOrNull == true -> Column(Modifier.fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(tr(text), style = Type.footnote, color = Palette.secondary, textAlign = TextAlign.Center)
            if (continuing) Spinner(14.dp) else SecondaryButton("Continue", action = continueChain)
        }
        else -> Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(tr(text), Modifier.fillMaxWidth(), style = Type.footnote, color = Palette.secondary, textAlign = TextAlign.Center)
            resend?.let { ResendLine(it, resendCancel) }
        }
    }
}

/** When a turn waiting for a usage limit to reset goes out again ("Will resend at 3:00 PM") with Cancel, then "Resent at
 *  3:00 PM" or "Resend cancelled" (iOS `ResendRow`). */
@Composable private fun ResendLine(resend: ResendNotice, cancel: ResendCancel) {
    val time = appFormat().clock(resend.at)
    val line = when (resend.state) {
        ResendState.Pending -> fill(tr("Will resend at {time}"), "time" to time)
        ResendState.Sent -> fill(tr("Resent at {time}"), "time" to time)
        ResendState.Cancelled -> tr("Resend cancelled")
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s8), verticalArrangement = Arrangement.spacedBy(Space.s6), itemVerticalAlignment = Alignment.CenterVertically) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Symbol("clock.arrow.circlepath", size = 14.dp, tint = Palette.secondary)
            Text(line, style = Type.footnote, color = Palette.secondary)
        }
        if (resend.state == ResendState.Pending) { if (cancel.busy) Spinner(14.dp) else SecondaryButton("Cancel", action = cancel.cancel) }
    }
}

/** Another agent took over the chat (or its own is back): tapping the line unfolds what the new agent was told. */
@Composable private fun AgentSwitchLine(text: String, carried: String?) {
    val label: @Composable RowScope.() -> Unit = {
        Symbol("arrow.turn.down.right", size = 13.dp, tint = Palette.secondary)
        Spacer(Modifier.width(Space.s6))
        Text(text, Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.secondary)
    }
    var expanded by remember { mutableStateOf(false) }
    if (carried.isNullOrEmpty()) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, content = label)
    else Disclosure(expanded, { expanded = !expanded }, Modifier.fillMaxWidth(), label) { CarriedText(carried) }
}

/** What an agent taking over was told, unfolded under its line. */
@Composable internal fun CarriedText(text: String) {
    SelectionContainer {
        Text(text, Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m)).background(Palette.bubbleAgent).padding(Space.s12),
            style = Type.footnote, color = Palette.secondary)
    }
}

/** The bot's current activity and elapsed time; with thinking `details` on (Settings), a tap unfolds the turn's steps. */
@Composable internal fun WorkingIndicator(bot: Bot, steps: List<Entry>, details: Boolean) {
    Box(Modifier.fillMaxWidth().padding(top = Space.s6, end = Space.s40)) {
        WorkingPill(bot.activity, bot.startedAt, needs = bot.status == "needsYou", steps, details)
    }
}

/** What a bot does now, since when, and whether it [needs] the user; with thinking `details` on, a tap unfolds its [steps]. */
@Composable internal fun WorkingPill(activity: String, startedAt: Long?, needs: Boolean, steps: List<Entry>, details: Boolean, modifier: Modifier = Modifier) {
    // Each turn starts folded.
    var expanded by remember(startedAt) { mutableStateOf(false) }
    val open = details && expanded
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.layout(), label = "Chevron")
    val action = tr(if (open) "Hide steps" else "Show steps")
    val state = tr(if (open) "Expanded" else "Collapsed")
    val toggle = if (!details) Modifier
        else Modifier.clickable(role = Role.Button, onClickLabel = action) { expanded = !expanded }.semantics { stateDescription = state }
    Column(modifier.then(if (open) Modifier.fillMaxWidth() else Modifier).animateContentSize(Motion.layoutSize)
        .clip(RoundedRectangle(Radius.bubble)).background(Palette.bubbleAgent).padding(horizontal = Space.s16, vertical = Space.s12)) {
        Row(Modifier.then(if (open) Modifier.fillMaxWidth() else Modifier).then(toggle),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            ThinkingOrb(if (needs) ThinkingOrbState.Listening else ThinkingOrbState.Working, 16.dp, if (needs) Palette.warning else Palette.secondary)
            Text(tr(activity.ifEmpty { "Working…" }), Modifier.weight(1f, fill = open), style = Type.subheadline,
                color = if (needs) Palette.warning else Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            startedAt?.let { Elapsed(it) }
            if (details) Symbol("chevron.right", Modifier.rotate(turn), size = 13.dp, tint = Palette.tertiary)
        }
        AnimatedVisibility(open, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
            exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) { WorkingSteps(steps) }
    }
}

/** The turn's thinking, narration, tool calls and plan: hugs them, scrolls past 280 dp, and follows new steps until
 *  the reader scrolls up. A turn can have none yet: Claude's thinking text arrives as its thinking ends. */
@Composable private fun WorkingSteps(steps: List<Entry>) {
    // Opens at the end, which the first layout clamps this to: from the top, the state's not yet known maximum would
    // read as a reader who scrolled up, and nothing would be followed.
    val scroll = rememberScrollState(initial = Int.MAX_VALUE)
    var follow by remember { mutableStateOf(true) }
    LaunchedEffect(scroll.isScrollInProgress) { if (!scroll.isScrollInProgress) follow = !scroll.canScrollForward }
    // Follows new steps once they're laid out, not a row the reader unfolds (that grows the box too).
    LaunchedEffect(steps) {
        if (!follow) return@LaunchedEffect
        withFrameNanos {}
        scroll.scrollTo(scroll.maxValue)
    }
    Column(Modifier.padding(top = Space.s12).heightIn(max = 280.dp).verticalScroll(scroll), verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        if (steps.isEmpty()) Text(tr("Nothing yet."), style = Type.body, color = Palette.tertiary)
        for ((entry, depth) in nestedSteps(steps)) key(entry.id) { Box(Modifier.nested(depth)) { StepRow(entry) } }
    }
}

/** `Text(date, style: .timer)`: the time since `startedAt`, every second. */
@Composable internal fun Elapsed(startedAt: Long) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(startedAt) { while (true) { now = System.currentTimeMillis(); delay(1000) } }
    Text(timerText(now - startedAt), style = Type.footnote.monospacedDigit, color = Palette.tertiary)
}

/** A length of time as the working line's timer writes it: "0:07", "12:30", "1:02:03". */
internal fun timerText(millis: Long): String {
    val seconds = maxOf(0, millis / 1000)
    return if (seconds >= 3600) "%d:%02d:%02d".format(seconds / 3600, seconds / 60 % 60, seconds % 60) else "%d:%02d".format(seconds / 60, seconds % 60)
}

/** In place of the messages of a group whose computer can't be read now: why. */
@Composable internal fun GroupAwayCard(group: Bot, state: AppState, words: String) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s24).padding(top = Space.s40), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        BotAvatar(group, state.bots, 72.dp, animated = false)
        Text(group.name, style = Type.title2.semibold, color = Palette.text)
        Text(words, style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
    }
}

/** The start of an empty chat: who the bot is and how it works. */
@Composable internal fun IntroCard(bot: Bot, state: AppState) {
    val members = bot.memberBots(state.bots)
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s24).padding(top = Space.s40), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        BotAvatar(bot, state.bots, 72.dp)
        Text(bot.name, style = Type.title2.semibold, color = Palette.text)
        val lines = if (bot.kind == "group") listOfNotNull(
            members.joinToString(" · ") { it.name }.takeIf { bot.name != members.joinToString(", ") { it.name } },
            bot.description.ifEmpty { null }) else listOfNotNull(
            if (bot.managedWorkspace) "${backendName(state, bot.backend)} · ${tr("Own folder")}"
            else fill(tr("{agent} in {path}"), "agent" to backendName(state, bot.backend), "path" to bot.cwd),
            bot.description.ifEmpty { null })
        for (line in lines) Text(line, style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
        Text(tr(if (bot.kind == "group") "The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up."
            else "Tell it what you need. You'll get a notification when it's done or needs you."),
            Modifier.padding(top = Space.s4), style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
    }
}

internal fun JsonObject.text(key: String): String? = this[key]?.jsonPrimitive?.contentOrNull

/** A permission or choice card's data: the last host's card, expired as the host restarted, whose request the agent
 *  sent again to the next one (iOS `EntryData.askedAgain`): its new card is below. */
internal val JsonObject.askedAgain: Boolean get() = (this["askedAgain"] as? JsonPrimitive)?.booleanOrNull == true
