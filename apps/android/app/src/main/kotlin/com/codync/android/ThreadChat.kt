package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.codync.android.core.Bot
import com.codync.android.core.ComposioApp
import com.codync.android.core.MarketConnector
import com.codync.android.core.Entry
import com.codync.android.core.LinkState
import com.codync.android.core.PendingSend
import com.codync.android.core.PullRequest
import com.codync.android.core.ShownPull
import com.codync.android.core.WhereLine
import com.codync.android.core.WorkAction
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.TaskKind
import com.codync.android.core.planContext
import com.codync.android.core.planHoldExplanation
import com.codync.android.core.planLinks
import com.codync.android.core.savedPlan
import com.codync.android.core.fill
import com.codync.android.core.hidingQueue
import com.codync.android.core.isToldToThread
import com.codync.android.core.queue
import com.codync.android.core.sharing
import com.codync.android.core.threadDraftKey
import com.codync.android.core.threadTranscript
import com.codync.android.core.waitingCard
import com.codync.android.core.toldLine
import com.codync.android.core.quickAction
import com.codync.android.core.whereLine
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException

/**
 * The thread of [bot]'s task [taskId] in the chat's own form (the desktop's `ThreadChat`, iOS `ThreadChatView`): the
 * user's messages and the thread's replies as the chat's bubbles, what it put in the bot's chat (a card to answer, a file,
 * an artifact) as the chat's own rows, what it was told folded on top, and while it works the chat's working line with
 * its steps. On top: Back, the bot (a thread without a bot: its agent) and the title over how it stands, its pull request,
 * and one capsule with Try again after a failure, the ring of its plan's usage, and ⋯ (Rename, Open chat ([openChat]; none
 * in the bot's details), Details ([openDetails], the bot's details; none for a thread without a bot, nor [inDetails],
 * pushed inside them), Stop, copy, Drop). A plan thread adds its plan to the capsule (a sheet with it), `Planning · read
 * only` under the title and its links to the work started from it (a working thread: to its plan), which open those threads
 * ([openThread]). Under it: the chat's composer writing to the thread, with the agent it runs on and where it works; for a
 * routine's run or another bot's request, why it is read only, and Stop while it runs. The transcript is fetched as it
 * opens and kept current from the computer's events (`AppStore.loadThread`).
 */
/** How often a shown thread's pull request is looked up again. */
private const val PR_REFRESH_MS = 2 * 60 * 1000L

@Composable internal fun ThreadChat(bot: Bot, taskId: String, state: AppState, store: AppStore, inDetails: Boolean,
    openDetails: ((DetailsRequest) -> Unit)?, openArtifact: (OpenArtifact) -> Unit, openThread: (String) -> Unit, back: () -> Unit,
    openChat: ((WorkTask) -> Unit)? = null) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Thread))
    // The task as it is now, kept as last seen once it leaves the box.
    var work by remember(taskId) { mutableStateOf<WorkTask?>(null) }
    bot.work.firstOrNull { it.id == taskId }?.let { if (it != work) work = it }
    val task = work
    // A task already gone from the box when its thread is asked for has nothing to show.
    LaunchedEffect(task == null) { if (task == null) back() }
    if (task == null) return
    val threadId = task.thread
    val live = task.status.live
    val online = state.actualConnection is LinkState.Ready
    ReadsInstalledSkills(state, store)
    var loaded by remember(threadId) { mutableStateOf(threadId == null) }
    var error by remember(threadId) { mutableStateOf<String?>(null) }
    var attempt by remember(threadId) { mutableIntStateOf(0) }
    // Read again when the link comes back (its catch-up carries no thread entries), when its hello says another host
    // version (the transcript is asked for by it) and when the thread's turn ends (its last rows).
    LaunchedEffect(threadId, attempt, online, state.hello?.text("version"), live) {
        if (threadId == null) return@LaunchedEffect
        try { store.loadThread(bot.id, threadId); loaded = true; error = null }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't complete the action." }
    }
    // Its pull request is looked up again as it shows, and every two minutes while it does: the bot's `work` carries
    // it, and the answer too, which is how an older thread, past `work`, gets it.
    // The answer shows while the task's own `pr` is still what it was when asked: a late answer never replaces a newer one.
    var shown by remember(threadId) { mutableStateOf<Pair<ShownPull, PullRequest?>?>(null) }
    val carried by rememberUpdatedState(task.pr)
    LaunchedEffect(bot.id, threadId) {
        if (threadId == null) return@LaunchedEffect
        while (true) {
            val asked = carried
            store.refreshThreadPr(bot.id, threadId)?.let { shown = it to asked }
            kotlinx.coroutines.delay(PR_REFRESH_MS)
        }
    }
    val answered = shown
    val pr = if (answered != null && answered.second == task.pr) answered.first.pr else task.pr
    DisposableEffect(threadId) {
        threadId?.let(store::watchThread)
        onDispose { threadId?.let(store::closeThread) }
    }
    // Read only while its tab shows: a notification opens another bot's chat on the Bots tab, the Threads tab staying composed.
    val onScreen = LocalTabShown.current
    DisposableEffect(threadId, onScreen) {
        if (threadId == null || !onScreen) return@DisposableEffect onDispose {}
        store.showThread(threadId)
        onDispose { store.hideThread(threadId) }
    }
    // What it put in the bot's chat, and the card it waits on, maybe further back than the rows loaded.
    val needsYou = task.status == WorkStatus.NeedsYou
    // Again once the chat's own paging (or the app's loading) ends: [holdChat] doesn't start while it runs.
    // Again as its tab shows once more: a chat opened on the Bots tab meanwhile took its place in memory.
    var held by remember(bot.id, needsYou, onScreen) { mutableStateOf(false) }
    LaunchedEffect(bot.id, needsYou, onScreen, state.loading, historyKey(bot.id) in state.busy) { if (onScreen && !held) held = store.holdChat(bot.id, task.takeIf { needsYou }) }
    val all = state.threadEntries[threadId].orEmpty()
    val thread = threadTranscript(all)
    // As in a chat: while the thread's turn runs, what the user wrote waits over the composer, not among the rows.
    val queued = thread.queue(live)
    val items = threadChatItems(all, state.entries.filter { it.botId == bot.id }, threadId, state.threadSends[taskId].orEmpty(), live, task.card?.id)
    // What the rows are drawn from, as in a chat: another bot at work, or this reply coming in, is no change to it.
    val around = rememberUnchanged(state.aroundRows())
    val details by ThinkingDetails.enabled.collectAsStateWithLifecycle()
    val list = rememberLazyListState()
    var confirming by remember { mutableStateOf(false) }
    var question by remember { mutableStateOf<WorkQuestion?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    var showingUsage by remember { mutableStateOf(false) }
    // Its brief and what was added to it, from a tap on its title.
    var showingWords by remember { mutableStateOf(false) }
    // The plan sheet, on a version (null: the latest).
    var planShown by remember { mutableStateOf<PlanOpen?>(null) }
    var headerHeight by remember { mutableIntStateOf(0) }
    val uri = LocalUriHandler.current
    var setupEntry by rememberSaveable { mutableStateOf<String?>(null) }
    var app by remember { mutableStateOf<ComposioApp?>(null) }
    var connector by remember { mutableStateOf<MarketConnector?>(null) }
    val connect = remember { ConnectionRequestActions({ id, item -> setupEntry = id; app = item }, { id, item -> setupEntry = id; connector = item }) }
    val openSettings = openDetails?.let { open -> { owner: Bot -> open(DetailsRequest.settings(owner.id)) } }
    val talks = task.talk && threadId != null
    // The message of the user's a rewind waits to be confirmed for; a thread they can write to offers it.
    var rewinding by remember { mutableStateOf<RewindTarget?>(null) }
    // The message whose text is open for selecting a part of it.
    var selecting by remember { mutableStateOf<Entry?>(null) }
    val rewind = { entry: Entry -> rewinding = RewindTarget(entry, bot.id, task.id, threadDraftKey(bot.id, task.id)) }.takeIf {
        talks && state.rewinds
    }
    var composerHeight by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    // Over the Threads tab it fills the screen and the chat scrolls under the status bar; in the bot's details, its sheet.
    val top = if (inDetails) 0.dp else WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    // The header's bottom: it grows with a plan's lines under the title.
    val headerBottom = maxOf(with(density) { headerHeight.toDp() }, top + GLASS_HEADER_HEIGHT)
    // As the bot's chat: the header's glass buttons float over the rows, which blur away under it and over the composer.
    GlassStage(Modifier.fillMaxSize().background(Palette.background).semantics { testTagsAsResourceId = true }, chrome = {
        ScrollEdge(Edge.Top, headerBottom + 34.dp)
        ScrollEdge(Edge.Bottom, with(density) { composerHeight.toDp() } + 4.dp, Modifier.align(Alignment.BottomCenter))
        val details = openDetails?.takeIf { !inDetails }
        val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
        val actions = ThreadMenuActions(online && workKey(bot.id) !in state.busy,
            openChat = openChat?.let { open -> { open(task) } },
            details = details?.let { open -> { open(DetailsRequest()) } },
            rename = { naming = Naming("Rename thread", task.title) { store.renameWork(bot.id, task.id, it) } }.takeIf { state.renamesThreads },
            routineRunsTalk = state.routineRunsTalk,
            openLink = { uri.open(it, OutboundLink.PullRequest) }, run = { action ->
                // The usage guard's setting is the bot's Settings, over the thread.
                store.runWork(action, task, bot, ask = { question = it }, settings = { openDetails?.invoke(DetailsRequest(DetailsTab.Settings)) })
                // Dropped, the task is gone from the box: nothing is left to show here.
                if (action == WorkAction.Drop) back()
            }, switchBack = task.fallback?.let { fallback ->
                StatusAction(fill(tr("Switch back to {agent}"), "agent" to backendName(state, fallback.head.agent))) { store.switchBack(bot.id, task.id) }
            }, home = state.home) {
            clipboard.setPrimaryClip(ClipData.newPlainText("Codync", it))
        }
        ThreadHeader(bot, task, pr, state, showsWhere = !talks, back, actions, showUsage = { showingUsage = true }, showWords = { showingWords = true },
            Modifier.onSizeChanged { headerHeight = it.height }.padding(top = top), showPlan = { planShown = PlanOpen(null) }, openThread = openThread)
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { composerHeight = it.height }
            .then(if (inDetails) Modifier else Modifier.imePadding().navigationBarsPadding())) {
            ThreadFooter(bot, task, state, store, talks, queued, online) { confirming = true }
        }
    }) {
            // In the thread's own chat, the "Work · <title>" line under its cards says nothing new (iOS `WorkThreadLine`).
            val threadRows = remember(bot.id, task.id) { ThreadRows { text -> store.sendToThread(bot.id, task.id, text) } }
            androidx.compose.runtime.CompositionLocalProvider(LocalInThread provides threadRows) {
            val rows = remember(items) { items.arriving() }
            // The working line as shown below: its coming back with the link is a new last row to glide to.
            ConversationList(list, rows, rev = all.maxOfOrNull { it.rev }, working = live && online,
                padding = PaddingValues(start = Space.s16, end = Space.s16, top = headerBottom + Space.s24, bottom = with(density) { composerHeight.toDp() } + Space.s8)) { arrivals ->
                val failure = error
                when {
                    failure != null -> item("note") { LoadFailure(failure) { attempt++ } }
                    !loaded -> item("note") { Loading() }
                    items.isEmpty() -> item("note") {
                        Text(tr("Nothing yet."), Modifier.fillMaxWidth().padding(top = Space.s10), style = Type.footnote, color = Palette.tertiary, textAlign = TextAlign.Center)
                    }
                }
                items(items, key = { it.id }) { item ->
                    RowIn(arrivals, item.id, item.mine) {
                        when (item) {
                            is ChatItem.Separator -> TimeSeparator(item.at)
                            is ChatItem.Message -> ThreadMessage(item, thread.told?.id, bot, around, store, connect, openSettings, openArtifact, rewind, selectText = { selecting = it }) {
                                planShown = PlanOpen(it)
                            }
                            is ChatItem.Pending -> PendingBubble(item.send, item.groupStart, around, store, retry = { store.deliverToThread(taskId, item.send) },
                                discard = { store.discardThreadSend(taskId, item.send.nonce) })
                            is ChatItem.Conversation -> ConversationCapsuleRow(bot.id, item.entry, item.link, around, store)
                            is ChatItem.Talks -> MoreRounds(bot.id, item.entries, around, store)
                            is ChatItem.Steps -> StepsLine(item.entries)
                            is ChatItem.Requests -> RequestRun(item.entries, state.hostName)
                        }
                    }
                }
                // Offline, "working" is only what the computer last said; it isn't shown as live.
                if (live && online) item("working") {
                    // The bot as the working line reads it, with the thread's own activity and how long that has run.
                    val working = bot.copy(status = if (needsYou) "needsYou" else "working", activity = phaseWords(task) ?: task.activity, startedAt = task.activeSince)
                    WorkingIndicator(working, workingSteps(all), details)
                }
            }
            }
    }
    StopWorkDialog(confirming, { confirming = false }) { store.stopWork(bot.id, taskId) }
    CodyncSheet(selecting, { selecting = null }) { SelectTextSheet(it.sentText(translator()), onReply = null) }
    RewindDialog(rewinding, store) { rewinding = null }
    WorkQuestionDialogs(question) { question = null }
    NameDialog(naming, "Thread name", { naming = null })
    CodyncSheet(showingUsage, { showingUsage = false }) { ThreadUsageSheet(bot, task, state) }
    CodyncSheet(showingWords, { showingWords = false }) { TaskWordsSheet(bot, task, store) }
    CodyncSheet(planShown, { planShown = null }) { PlanSheet(bot.id, task.id, it.version, task.planDoc?.version, store) }
    CodyncSheet(app, { app = null; setupEntry = null }) { ComposioConnectSheet(it, state, store, setupEntry) { store.refreshPlugins() } }
    CodyncSheet(connector, { connector = null; setupEntry = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Chat, setupEntry) }
}

/**
 * Under the thread: what its agent runs in the background, then the chat's composer writing to it ([talks]), with the
 * agent it runs on and where it works; else, for a routine's run or another bot's request, why it is read only, and Stop
 * while it runs. [stop] asks first.
 */
@Composable private fun ThreadFooter(bot: Bot, task: WorkTask, state: AppState, store: AppStore, talks: Boolean, queued: List<Entry>,
    online: Boolean, stop: () -> Unit) = Column {
    BackgroundCapsule(task)
    task.thread?.let { BrowserCapsule(it, bot.name, state, store) }
    ThreadBox(bot, task, state, store, talks, queued, online, stop)
}

@Composable private fun ThreadBox(bot: Bot, task: WorkTask, state: AppState, store: AppStore, talks: Boolean, queued: List<Entry>,
    online: Boolean, stop: () -> Unit) {
    val live = task.status.live
    val readOnly = readOnlyLine(task, state.routineRunsTalk)
    val draftKey = threadDraftKey(bot.id, task.id)
    if (talks) ThreadComposer(state, store, draftKey, task.talkFiles, queued, steer = { store.steerThread(bot.id, task.id, it) },
        remove = { store.unqueueThread(bot.id, task.id, it) }, edit = { store.recallQueued(it, draftKey, bot.id, task.id) },
        working = live, stop = stop,
        accessory = { Box(Modifier.weight(1f, fill = false)) { ThreadRunsOn(bot, task, state, store) } }, bot = bot) { message, clear -> store.sendToThread(bot.id, task.id, message, draftKey); clear() }
    else if (readOnly != null) Row(Modifier.fillMaxWidth().padding(horizontal = Space.s20, vertical = Space.s10), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8, Alignment.CenterHorizontally)) {
        Text(tr(readOnly), Modifier.weight(1f, fill = false), style = Type.footnote, color = Palette.tertiary, textAlign = TextAlign.Center)
        // It can't be written to, but a run under way can still be stopped.
        if (live) IconButton("Stop", "stop.fill", enabled = online && workKey(bot.id) !in state.busy, action = stop)
    }
}

/**
 * One of the thread's messages: what it was told first ([toldId]) folded, what the host told it later as a quote, its
 * own messages and replies as the chat's plain bubbles; what it put in the bot's chat is that chat's entry, answered and
 * opened here as there.
 */
@Composable private fun ThreadMessage(item: ChatItem.Message, toldId: String?, bot: Bot, state: AppState, store: AppStore,
    connect: ConnectionRequestActions, openSettings: ((Bot) -> Unit)?, openArtifact: (OpenArtifact) -> Unit, rewind: ((Entry) -> Unit)?,
    selectText: (Entry) -> Unit, openPlan: (Int) -> Unit) {
    val entry = item.entry
    val own = entry.botId != bot.id
    val saved = entry.savedPlan
    when {
        own && entry.id == toldId -> FoldedText("What it was told", entry.text)
        // A plan thread's save: one compact row that opens that version.
        own && saved != null -> PlanNotice(entry.text, "doc.text") { openPlan(saved.version) }
        // What the host told it later (a new brief) reads as a quote, not as something the user typed.
        own && entry.isToldToThread -> Column(Modifier.padding(top = Space.s10, start = Space.s4, end = Space.s4), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            ToldSource(entry.toldLine(translator()))
            SelectionContainer { Text("“${entry.text}”", style = Type.subheadline, color = Palette.secondary) }
        }
        own && (entry.kind == "user" || entry.kind == "agent") -> Column(Modifier.padding(top = if (item.groupStart) Space.s12 else Space.s4)) {
            // A plan opened from the chat: the chat's last messages, folded above its topic.
            entry.planContext?.let { FoldedText("From the chat", it) }
            PlainMessageRow(entry, bot, state, store, selectText = { selectText(entry) }, rewind = rewind?.takeIf { entry.isRewindable }?.let { { it(entry) } })
        }
        else -> ChatRow(entry, item.groupStart, bot, state, store, reply = null, selectText = { selectText(entry) },
            connect = connect, openSettings = openSettings, openArtifact = openArtifact)
    }
}

/** Whose words a quote is ([toldLine]): on one line where it fits, else what follows the source wraps under it, whole. */
@Composable private fun ToldSource(line: List<String>) {
    if (line.isEmpty()) return
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Symbol("arrow.turn.down.right", Modifier.padding(top = Space.s4), size = 11.dp, tint = Palette.tertiary)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(line.first(), style = Type.footnote, color = Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (line.size > 1) Text(line.drop(1).joinToString(" ") { "· $it" }, style = Type.footnote, color = Palette.tertiary)
        }
    }
}

/**
 * A thread's rows in the chat's form (the desktop's `buildChat`): what it was told first, then its messages with what it
 * ([threadId]) put in the bot's [chat] where it came, and the user's [sends] on their way. Its steps are no rows (they
 * show in the working line), nor, while it is [live], the user's messages that wait above the composer.
 */
internal fun threadChatItems(entries: List<Entry>, chat: List<Entry>, threadId: String?, sends: List<PendingSend>, live: Boolean,
    cardId: String?): List<ChatItem> {
    val thread = threadTranscript(entries)
    val own = listOfNotNull(thread.told) + thread.hidingQueue(live)
    val shown = if (threadId == null) own else sharing(own, chat.filter { it.isShown }, threadId)
    // A send whose message arrived shows as that message, wherever it is (waiting above the composer too). The card it
    // waits on is the last row, however much the agent wrote after asking.
    return chatItems(shown.filter { it.isChat }, sends.filter { send -> entries.none { it.clientNonce == send.nonce } },
        lastId = waitingCard(own, shown, cardId)?.id)
}

/**
 * Back, the bot (a thread without a bot: the agent it runs on) and the task's title (a tap opens [showWords]) over one quiet line (its status and
 * how long its thread has run, then where it works when the composer's row doesn't say: [showsWhere]), its pull request
 * (a tap opens it), and one glass capsule (Claude's header): Try again once it failed or was stopped, the ring of its
 * plan's usage (when the computer reads that plan; a tap opens [showUsage]), and ⋯ with the rest ([threadMenuItems] on [actions]).
 * As in the chat's bar, its words keep one size.
 */
@Composable private fun ThreadHeader(bot: Bot, task: WorkTask, pr: PullRequest?, state: AppState, showsWhere: Boolean, back: () -> Unit,
    actions: ThreadMenuActions, showUsage: () -> Unit, showWords: () -> Unit, modifier: Modifier, showPlan: () -> Unit, openThread: (String) -> Unit) {
    Row(modifier.fillMaxWidth().padding(top = Space.s6).padding(horizontal = Space.s16).heightIn(min = 44.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        GlassBackButton(back)
        FixedTextSize { Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            FacedTitle(Modifier.testTag("thread-title").plainButton(action = showWords), face = {
                if (bot.plain) AgentIcon(agentRegistry(state, task.agentOf(bot) ?: bot.backend), 18.dp) else BotAvatar(bot, state.bots, 22.dp, animated = false)
            }) {
                Text(task.title, Modifier.semantics { heading() }, style = Type.footnote.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s12, Alignment.CenterHorizontally), itemVerticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.testTag("thread-status").semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    // The word beside it says the same.
                    Box(Modifier.clearAndSetSemantics {}) { WorkMark(task.status) }
                    Text(tr(task.status.title), style = Type.footnote, color = Palette.secondary, maxLines = 1)
                    Box(Modifier.goneWithoutRoom(whole = true)) { WorkElapsed(task) }
                }
                startedByLine(task, translator())?.let { Text(it, style = Type.footnote, color = Palette.tertiary, maxLines = 1) }
                groupLine(task, translator(), state.bots)?.let { Text(it, style = Type.footnote, color = Palette.tertiary, maxLines = 1) }
                if (showsWhere) whereLine(task, state.home)?.let { WherePath(it, Modifier.weight(1f, fill = false)) }
            }
            PlanLines(task.kind == TaskKind.Plan, task.planHoldExplanation, planLinks(task, bot.work), openThread)
        } }
        pr?.let { PullChip(it) }
        ThreadBarActions(bot, task, actions, showUsage, showPlan)
    }
}

/**
 * The bot's face before its thread's title. The title says which thread this is: where a narrow phone's buttons leave it
 * less than [LEAST_TITLE] ems beside the face, the face gives it its place (iOS `FacedTitle`).
 */
@Composable internal fun FacedTitle(modifier: Modifier, face: @Composable () -> Unit, title: @Composable () -> Unit) =
    Layout(listOf(face, title), modifier) { (faces, titles), constraints ->
        val mark = faces.single().measure(Constraints())
        val words = titles.single()
        val beside = constraints.maxWidth - mark.width - Space.s8.roundToPx()
        val least = (Type.footnote.fontSize.toPx() * LEAST_TITLE).roundToInt()
        val faced = beside >= minOf(least, words.maxIntrinsicWidth(Constraints.Infinity))
        val start = if (faced) mark.width + Space.s8.roundToPx() else 0
        val said = words.measure(Constraints(maxWidth = constraints.maxWidth - start))
        val height = maxOf(mark.height, said.height)
        layout(start + said.width, height) {
            if (faced) mark.placeRelative(0, (height - mark.height) / 2)
            said.placeRelative(start, (height - said.height) / 2)
        }
    }

private const val LEAST_TITLE = 8

/** The header's capsule: a plan thread's plan, Try again after a failure, the ring of how much of its plan its account has used, and ⋯. */
@Composable private fun ThreadBarActions(bot: Bot, task: WorkTask, actions: ThreadMenuActions, showUsage: () -> Unit, showPlan: () -> Unit) {
    Row(Modifier.height(44.dp).glass(Capsule()).padding(horizontal = Space.s4), verticalAlignment = Alignment.CenterVertically) {
        FixedTextSize {
            // A plan thread's plan, once it saved one.
            task.planDoc?.let { PlanButton(it, showPlan) }
            quickAction(task, bot.work, bot.maxThreads)?.let { quick ->
                val label = tr(quick.title)
                Box(Modifier.size(40.dp).testTag("thread-quick-action").clickable(enabled = actions.enabled, role = Role.Button) { actions.run(quick) }
                    .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
                    Symbol(quick.symbol, size = 20.dp, tint = Palette.text)
                }
            }
            task.plan?.let { plan ->
                Box(Modifier.size(40.dp).testTag("thread-usage").clickable(role = Role.Button, onClick = showUsage), contentAlignment = Alignment.Center) {
                    UsageRing(plan)
                }
            }
        }
        DropdownMenu({ threadMenuItems(task, bot, actions) }, Modifier.size(40.dp).testTag("thread-more"), label = "More") {
            Symbol("ellipsis", size = 22.dp, tint = Palette.text)
        }
    }
}

/**
 * What the thread runs on, in its composer's row: the agent, or where the computer can switch it its model
 * ([ThreadModelChip]). Where it works is the ⋯ menu's ([threadMenuItems]), which a narrow row has no room for.
 */
@Composable private fun ThreadRunsOn(bot: Bot, task: WorkTask, state: AppState, store: AppStore) {
    val agent = task.agentOf(bot) ?: bot.backend
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        // A row with no model: an older host.
        if (state.switchesThreadModels && task.model != null) ThreadModelChip(bot.id, task, agent, state, store, readOnly = task.kind == TaskKind.Plan)
        else Row(Modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            AgentIcon(agentRegistry(state, agent), 14.dp)
            Text(backendName(state, agent), style = Type.footnote, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Where the thread works, as its row says it; a tap copies the full path and says so for a moment. */
@Composable private fun WherePath(where: WhereLine, modifier: Modifier) {
    val path = where.path ?: return WhereLabel(where, modifier)
    val (copied, copy) = rememberCopyPath()
    WhereLabel(where, modifier.testTag("thread-where").clickable(role = Role.Button, onClickLabel = tr("Copy path")) { copy(path) }.semantics { liveRegion = LiveRegionMode.Polite }, text = if (copied) tr("Path copied") else whereText(where))
}

/** Words folded on top of a thread under [title]: what the host told it first (the task's prompt), or the chat's last
 *  messages a plan opened with. */
@Composable private fun FoldedText(title: String, text: String) {
    var expanded by rememberSaveable { mutableStateOf(false) }
    Disclosure(expanded, { expanded = !expanded }, Modifier.fillMaxWidth().padding(top = Space.s6), label = {
        Text(tr(title), style = Type.footnote.medium, color = Palette.secondary)
    }) {
        SelectionContainer {
            Text(text, Modifier.fillMaxWidth().clip(RoundedRectangle(Radius.m)).background(Palette.bubbleAgent).padding(Space.s12),
                style = Type.footnote, color = Palette.secondary)
        }
    }
}

/** The plan sheet asked for: on [version], or the latest (null). */
private data class PlanOpen(val version: Int?)

@Composable private fun Loading() {
    val label = tr("Loading")
    Box(Modifier.fillMaxWidth().padding(top = Space.s10).clearAndSetSemantics { contentDescription = label }, contentAlignment = Alignment.Center) { Spinner(14.dp) }
}

@Composable private fun LoadFailure(message: String, retry: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(top = Space.s10), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Text(tr(message), style = Type.footnote, color = Palette.danger, textAlign = TextAlign.Center)
        LinkButton("Try again", action = retry)
    }
}
