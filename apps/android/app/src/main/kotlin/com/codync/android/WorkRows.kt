package com.codync.android

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.LinkState
import com.codync.android.core.GroupChat
import com.codync.android.core.NotificationDot
import com.codync.android.core.SourceKind
import com.codync.android.core.WorkAction
import com.codync.android.core.WorkTask
import com.codync.android.core.WhereKind
import com.codync.android.core.WhereLine
import com.codync.android.core.WorkStatus
import com.codync.android.core.whereLine
import com.codync.android.core.fill
import com.codync.android.core.givesWay
import com.codync.android.core.workActions
import com.codync.android.design.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

// The rows of a bot's timeline (`WorkTimeline`) and what they share with the capsule: a task's mark, its words and
// its time.

/** The card a needs-you [task] waits on ([WorkTask.card]), among its bot's chat [entries], once they hold it. */
internal fun pendingCard(entries: List<Entry>, task: WorkTask): Entry? = task.card?.let { card -> entries.firstOrNull { it.id == card.id } }

/** How a card lists its tasks ([WorkRowsHost]): [Numbered] with each row's turn in the mark's place (the event box);
 *  [Outside] for the threads that take no seat, each with its ⓘ, whose opening is counted (`outside_thread_opened`). */
internal enum class WorkRowList { Plain, Numbered, Outside }

/**
 * A bot's work rows with what they need around them (the desktop's `LiveWork`): each row's actions and the Stop and
 * Cut in dialogs. [content] places the rows: its `rows(tasks, list)` adds one per task to a card, as [WorkRowList] says.
 * A row that needs the user goes to its card in the chat ([openCard], which finds it there; null where that chat isn't
 * at hand). Any other row of a task a thread has or had opens its thread ([openThread]); one that waits without one opens what it was given ([TaskWordsSheet]). A row waiting for usage offers
 * the bot's settings ([openSettings]).
 */
@Composable internal fun WorkRowsHost(bot: Bot, state: AppState, store: AppStore, openCard: ((WorkTask) -> Unit)?, openThread: (WorkTask) -> Unit,
    openSettings: () -> Unit, content: @Composable (rows: CardRows.(List<WorkTask>, WorkRowList) -> Unit) -> Unit) {
    // A change reaches the computer one at a time, and only while it's there.
    val enabled = state.actualConnection is LinkState.Ready && workKey(bot.id) !in state.busy
    val chat = state.entries.filter { it.botId == bot.id }
    var question by remember(bot.id) { mutableStateOf<WorkQuestion?>(null) }
    // The waiting task whose brief and later words show.
    var reading by remember(bot.id) { mutableStateOf<WorkTask?>(null) }
    content { tasks, list ->
        for ((index, task) in tasks.withIndex()) row {
            val ask = task.card?.takeIf { task.status == WorkStatus.NeedsYou }?.ask(translator())
            // A row with a thread opens it, one that needs the user too (the thread shows the card it waits on; a usage
            // limit's resend has none in the chat); one that needs the user without a thread, the chat at its card.
            val open: (() -> Unit)? = when {
                task.thread != null -> { {
                    if (task.status == WorkStatus.NeedsYou) Analytics.capture(AnalyticsEvent.NeedsYouOpened(NeedsYouTarget.Thread))
                    openThread(task)
                } }
                task.status == WorkStatus.NeedsYou && openCard != null -> { { openCard(task) } }
                // Nothing worked on it yet: what it was given.
                task.status == WorkStatus.Waiting -> { { reading = task } }
                else -> null
            }
            val counted = if (list == WorkRowList.Outside) open?.let { { Analytics.capture(AnalyticsEvent.OutsideThreadOpened(OutsideThreadKind.Thread)); it() } } else open
            WorkRow(task, ask ?: taskLine(task, translator(), appFormat()::clock), workActions(task, bot.work, bot.maxThreads, bot.slowNearLimit), enabled, counted, state.home,
                number = (index + 1).takeIf { list == WorkRowList.Numbered }, outside = list == WorkRowList.Outside, source = { SourceMark(task, state.bots) }) {
                store.runWork(it, task, bot, ask = { question = it }, settings = openSettings)
            }
        }
    }
    WorkQuestionDialogs(question) { question = null }
    CodyncSheet(reading, { reading = null }) { task -> TaskWordsSheet(bot, bot.work.firstOrNull { it.id == task.id } ?: task, store) }
}

/** What Stop or Cut in asks about before it acts (iOS `WorkQuestion`): [task] of [bot]'s, on [store]'s computer. */
internal class WorkQuestion(val cutIn: Boolean, val task: WorkTask, val bot: Bot, val store: AppStore)

/**
 * Does [action] on [task] of [bot]'s; Stop and Cut in ask first ([ask], answered by [WorkQuestionDialogs]), and the usage
 * setting opens the bot's settings ([settings]).
 */
internal fun AppStore.runWork(action: WorkAction, task: WorkTask, bot: Bot, ask: (WorkQuestion) -> Unit, settings: () -> Unit) = when (action) {
    WorkAction.Stop -> ask(WorkQuestion(cutIn = false, task, bot, this))
    WorkAction.CutIn -> ask(WorkQuestion(cutIn = true, task, bot, this))
    WorkAction.StartAnyway -> workStartAnyway(bot.id, task.id)
    WorkAction.Settings -> settings()
    WorkAction.First -> workFirst(bot.id, task.id)
    WorkAction.Drop -> dropWork(bot.id, task.id)
    WorkAction.Retry -> retryWork(bot.id, task.id)
}

/** Stop's and Cut in's dialogs for [question]; [dismiss] clears it. */
@Composable internal fun WorkQuestionDialogs(question: WorkQuestion?, dismiss: () -> Unit) {
    // Kept while its dialog fades out.
    val asked = lastOf(question)
    StopWorkDialog(question?.cutIn == false, dismiss) { asked?.let { it.store.stopWork(it.bot.id, it.task.id) } }
    CutInDialog(question?.takeIf { it.cutIn }?.task, asked?.bot?.work.orEmpty().filter(::givesWay), dismiss) { task, insteadOf ->
        asked?.let { it.store.workCutIn(it.bot.id, task.id, insteadOf.id) }
    }
}

/**
 * One task (iOS `WorkRow`): its mark, title, what goes on ([subtitle]) and where it works, its time, and the action that matters most
 * (the first of [actions]); all of them are in its touch-and-hold menu. Tapping it runs [open]. [home]: the computer's, which its folder shows as `~`. [number]: its turn in
 * the event box, in the mark's place. [outside]: it takes no seat, and its ⓘ says so. [source]: where it came from, before its title.
 */
@Composable internal fun WorkRow(task: WorkTask, subtitle: String, actions: List<WorkAction>, enabled: Boolean, open: (() -> Unit)?, home: String,
    number: Int? = null, outside: Boolean = false, source: @Composable () -> Unit = {}, run: (WorkAction) -> Unit) {
    val ended = task.status.ended
    Row(Modifier.fillMaxWidth().heightIn(min = 36.dp).contextActions(onClick = open) {
        actions.map { action -> MenuItem(action.title, icon = action.symbol, destructive = action.destructive, enabled = enabled) { run(action) } }
    }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        if (number == null) WorkMark(task.status)
        else Text("$number", Modifier.widthIn(min = 16.dp), style = Type.footnote.monospacedDigit, color = Palette.tertiary, textAlign = TextAlign.Center)
        WordsRow(Modifier.weight(1f), gap = Space.s8, words = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                source()
                Text(task.title, style = Type.body, color = Palette.text, maxLines = 1)
            }
            Text(subtitle, style = Type.footnote, color = if (ended && task.status != WorkStatus.Done) Palette.danger else Palette.secondary,
                maxLines = 2)
            whereLine(task, home)?.let { WhereLabel(it) }
        }) {
            WorkElapsed(task)
            if (open != null && ended) Symbol("chevron.right", size = 13.dp, tint = Palette.tertiary)
            if (outside) OutsideLimitInfo()
            val primary = actions.firstOrNull() ?: return@WordsRow
            // Icon-only, but Cut in: no icon says it.
            if (primary == WorkAction.CutIn) Text(tr(primary.title), Modifier.plainButton(enabled) { run(primary) }.outline().pill(Color.Transparent),
                style = Type.footnote.medium, color = Palette.text)
            else IconButton(primary.title, primary.symbol, enabled = enabled) { run(primary) }
        }
    }
}

/**
 * Where a task came from, before its title: the routine symbol for a routine's run, the asking bot's small avatar
 * for a request (one of this computer's [bots]); nothing for the bot's own work or an asker that isn't here.
 */
@Composable private fun SourceMark(task: WorkTask, bots: List<Bot>) {
    val source = task.source ?: return
    if (source.kind == SourceKind.Routine) return Symbol("clock.arrow.circlepath", size = 13.dp, tint = Palette.secondary, contentDescription = tr("Routine"))
    val asking = bots.firstOrNull { it.id == source.id && !it.deleted } ?: return
    Box(Modifier.semantics { contentDescription = asking.name }) { BotAvatar(asking, bots, 14.dp, animated = false) }
}

/**
 * One of the bot's group chats at work (desktop `GroupChatRow`): its mark, the group symbol and the group's name
 * (one of this computer's [bots]), what it does, its time, its ⓘ (it is outside the limit). Its card row opens the
 * group's chat, where its words and cards are.
 */
@Composable internal fun GroupChatRow(reply: GroupChat, bots: List<Bot>) {
    val group = bots.firstOrNull { it.id == reply.group }
    Row(Modifier.fillMaxWidth().heightIn(min = 36.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        WorkMark(reply.status)
        WordsRow(Modifier.weight(1f), gap = Space.s8, words = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Symbol("bubble.left.and.bubble.right", size = 13.dp, tint = Palette.secondary, contentDescription = tr(if (group?.conversation != null) "Conversation" else "Group chat"))
                Text(group?.name ?: tr("Group chat"), style = Type.body, color = Palette.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Text(groupChatLine(reply, translator()), style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }) {
            reply.startedAt?.let { Elapsed(it) }
            OutsideLimitInfo()
        }
    }
}

/** The ⓘ at the end of a row outside the limit (iOS `OutsideLimitInfo`): what that means, in a dialog. */
@Composable private fun OutsideLimitInfo() {
    var explaining by remember { mutableStateOf(false) }
    IconButton("Outside the thread limit", "info.circle") { explaining = true }
    NoticeDialog("Outside the limit", explaining, { explaining = false },
        message = "It doesn't take one of the bot's seats under Threads at once: it runs beside the threads that do.")
}

/** A thread the bot could still start, among the ones that run: one faint row, so the ceiling is visible. */
@Composable internal fun FreeRow() {
    Row(Modifier.fillMaxWidth().heightIn(min = 36.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
        Box(Modifier.size(16.dp), contentAlignment = Alignment.Center) { Box(Modifier.size(10.dp).border(1.5.dp, Palette.border, CircleShape)) }
        Text(tr("Free"), style = Type.body, color = Palette.tertiary)
    }
}

/** A task's status as a mark (iOS `WorkMark`): attention, the thinking orb, a faint ring (waiting), a ring (done), the danger mark. */
@Composable internal fun WorkMark(status: WorkStatus) {
    val word = tr(status.title)
    Box(Modifier.size(16.dp).semantics { contentDescription = word }, contentAlignment = Alignment.Center) {
        when (status) {
            WorkStatus.NeedsYou -> ThinkingOrb(ThinkingOrbState.Listening, 14.dp, Palette.warning)
            WorkStatus.Working -> ThinkingOrb(size = 13.dp, color = Palette.secondary)
            WorkStatus.Waiting -> Box(Modifier.size(10.dp).border(1.5.dp, Palette.tertiary, CircleShape))
            WorkStatus.Done -> Box(Modifier.size(10.dp).border(1.5.dp, Palette.secondary, CircleShape))
            WorkStatus.Failed, WorkStatus.Stopped -> NotificationDotView(NotificationDot.Failed, label = status.title)
        }
    }
}

/**
 * Where a task's thread works ([whereLine]), on its row and in its thread's header: the folder or the branch symbol, then
 * [text] (the folder or the branch unless said), cut in the middle when it doesn't fit.
 */
@Composable internal fun WhereLabel(where: WhereLine, modifier: Modifier = Modifier, text: String = whereText(where)) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol(where.kind.symbol, size = 12.dp, tint = Palette.tertiary)
        Text(text, style = Type.caption, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
}

/** What a where line says: its folder or branch, or "Own folder" in the user's language. */
@Composable internal fun whereText(where: WhereLine) = if (where.verbatim) where.text else tr(where.text)

/** How long a thread has had a task (iOS `WorkElapsed`): counting while it works, fixed once it ended. */
@Composable internal fun WorkElapsed(task: WorkTask) {
    val started = task.startedAt ?: return
    val ended = task.endedAt
    if (ended != null) Text(timerText(ended - started), style = Type.footnote.monospacedDigit, color = Palette.tertiary)
    else if (task.status.live) Elapsed(started)
}

/** Asks which of the [live] tasks gives way to [task] (null: closed): its title, what it does, how long. */
@Composable internal fun CutInDialog(task: WorkTask?, live: List<WorkTask>, dismiss: () -> Unit, cutIn: (WorkTask, WorkTask) -> Unit) {
    // The dialog keeps its task while it fades out.
    var shown by remember { mutableStateOf(task) }
    if (task != null && task != shown) shown = task
    val asking = shown ?: return
    val translate = translator()
    val now = System.currentTimeMillis()
    ConfirmationDialog(fill("Let \"{title}\" cut in", "title" to asking.title), task != null, dismiss,
        message = "Every thread is busy. Pick the task that gives way: its thread closes and the task starts again later.") {
        live.map { giving -> DialogAction(cutInChoice(giving, now, translate), verbatim = true) { cutIn(asking, giving) } }
    }
}

/** A live task in the cut-in dialog: its title, what it does, how long. */
internal fun cutInChoice(task: WorkTask, now: Long, tr: (String) -> String): String = listOfNotNull(
    task.title,
    if (task.status == WorkStatus.NeedsYou) tr(task.status.title) else (phaseWords(task) ?: task.activity.takeIf(String::isNotEmpty))?.let(tr),
    task.startedAt?.let { timerText(now - it) },
).joinToString(" · ")
