package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.codync.android.core.*
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlinx.coroutines.delay

/**
 * One endless conversation with a bot or a group, as iOS `ChatView`: only deliberate messages
 * show; tool calls and thinking live in "Full conversation". `editGroup` opens a group's editor (its details).
 */
@Composable fun ChatScreen(state: AppState, store: AppStore, editGroup: (Bot) -> Unit) {
    val bot = state.bots.firstOrNull { it.id == state.selectedBot } ?: return
    key(state.contextId, state.generation, bot.id) { ChatView(bot, state, store, editGroup) }
}

@Composable private fun ChatView(bot: Bot, state: AppState, store: AppStore, editGroup: (Bot) -> Unit) {
    StoredMessages(store) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Chat))
    val context = LocalContext.current
    // The bot's details sheet and the page it opens on.
    var details by remember(bot.id) { mutableStateOf<DetailsRequest?>(null) }
    val openRoutine = { id: String -> details = DetailsRequest(routineId = id) }
    // The artifact open full size, over the chat and its details.
    var viewing by remember(bot.id) { mutableStateOf<OpenArtifact?>(null) }
    /** The voice call whose conversation is open (its line's entry id). */
    var callLine by remember(bot.id) { mutableStateOf<String?>(null) }
    // The approval card a needs-you task's row in the details led to, or the message a tapped quote quotes (an entry id),
    // and the find step it came at: brought into view once.
    var revealed by remember(bot.id) { mutableStateOf<Pair<String, Int>?>(null) }
    var micDenied by remember { mutableStateOf(false) }
    var setupEntry by rememberSaveable { mutableStateOf<String?>(null) }
    var app by remember { mutableStateOf<ComposioApp?>(null) }
    var connector by remember { mutableStateOf<MarketConnector?>(null) }
    val connect = ConnectionRequestActions({ id, item -> setupEntry = id; app = item }, { id, item -> setupEntry = id; connector = item })
    val startCall = rememberStartVoice(bot.id, state, store) { micDenied = true }
    // "Talk to Codync" asked for a call here: taken even during a call, so it can't start one after it.
    LaunchedEffect(state.callRequest) { if (store.takeCallRequest(bot.id) && state.voice == null) startCall() }
    ReadsInstalledSkills(state, store)
    // The view of all bots' work asked for this bot's details (a heading), or for one of its threads there (a row).
    LaunchedEffect(state.detailsRequest) { store.takeDetailsRequest(bot.id)?.let { if (bot.kind != "group") details = it } }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    var composerHeight by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    // The message the composer quotes, and the part of it the user selected (null: all of it), until it sends or this chat closes.
    var replyId by rememberSaveable(bot.id) { mutableStateOf<String?>(null) }
    var replyPart by rememberSaveable(bot.id) { mutableStateOf<String?>(null) }
    val replyTo = state.entries.firstOrNull { it.id == replyId && it.botId == bot.id }?.replyQuote(replyPart)
    val reply = { entry: Entry, part: String? -> replyId = entry.id; replyPart = part }
    // The message whose text is open to select a part of.
    var selecting by remember(bot.id) { mutableStateOf<Entry?>(null) }
    // The message a rewind waits to be confirmed for; a bot's own chat on a computer that rewinds offers it.
    var rewinding by remember(bot.id) { mutableStateOf<RewindTarget?>(null) }
    val rewind = { entry: Entry -> rewinding = RewindTarget(entry, bot.id, taskId = null, draftKey = bot.id) }.takeIf {
        bot.kind != "group" && state.rewinds
    }
    // The chat ignores Full conversation over it: it stays put underneath.
    val chatState = state.copy(trace = false)
    // Find in the conversation: null while its bar is closed; each step bumps `findStep` to bring the match into view.
    var find by remember(bot.id) { mutableStateOf<ConversationFind?>(null) }
    var findStep by remember(bot.id) { mutableIntStateOf(0) }
    val reveal = { id: String -> findStep++; revealed = id to findStep }
    // A needs-you row (the details', or the view of all bots' work) asked for its card: brought into view once this chat
    // holds it, paged back for while the rows loaded don't (iOS `card(for:in:)`), again once a page the chat asked for
    // itself lands.
    val asked = state.cardRequest?.takeIf { it.first == bot.id }?.second
    val askedCard = asked?.let { task -> pendingCard(state.entries.filter { it.botId == bot.id }, task) }
    LaunchedEffect(askedCard?.id) { if (askedCard != null && store.takeCardRequest(bot.id, found = true)) { details = null; reveal(askedCard.id) } }
    LaunchedEffect(asked, historyKey(bot.id) in state.busy) { if (asked != null && askedCard == null) store.pageToCard(bot.id, asked) }
    val routineRuns by RoutineRuns.enabled.collectAsStateWithLifecycle()
    val matches = find?.let { ConversationFind.matches(findable(chatState.chatItems(bot, routineRuns)), it.query) }.orEmpty()
    // A card or quote brought into view since find's last step is what the chat shows, without find's match.
    val shown = find?.index(matches)?.let(matches::get)?.takeIf { revealed?.second != findStep }
    // The first match found is held, so earlier messages with matches loading above don't move it.
    LaunchedEffect(find?.shown == null && matches.isNotEmpty()) { find = find?.pinned(matches) }
    /** `conversation_find_searched` once per text: whether it found anything, never the text. */
    fun reportFind(found: Boolean) {
        find?.searched()?.let { find = it; Analytics.capture(AnalyticsEvent.ConversationFindSearched(found)) }
    }
    val openFind = {
        if (find == null) { Analytics.capture(AnalyticsEvent.ConversationFindOpened); find = ConversationFind(); revealed = null }
    }
    val stepFind = { forward: Boolean -> find = find?.step(forward, matches); findStep++; reportFind(matches.isNotEmpty()) }
    // A new text shows its first match; it counts as searched once typing pauses.
    LaunchedEffect(find?.query) {
        findStep++
        delay(700)
        reportFind(matches.isNotEmpty())
    }
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
        // Down to just above the header's bottom; the bottom one stops under Jump to latest.
        ScrollEdge(Edge.Top, top + 84.dp)
        ScrollEdge(Edge.Bottom, with(density) { composerHeight.toDp() } + 4.dp, Modifier.align(Alignment.BottomCenter))
        val openTitle = { if (bot.kind == "group") editGroup(bot) else details = DetailsRequest() }
        ChatHeader(bot, state, store, openFind, openTitle.takeIf { bot.conversation == null })
        // The call and the find bar float over the chat under the header, as on iOS; the chat stays readable and usable.
        Column(Modifier.padding(top = top + 54.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            AnimatedVisibility(state.voice != null,
                enter = fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { -it }, exit = fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { -it }) {
                state.voice?.let { CallBar(it, state, store) }
            }
            AnimatedVisibility(find != null,
                enter = fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { -it }, exit = fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { -it }) {
                find?.let { current ->
                    // Closing clears the highlight with the bar.
                    FindBar(current, matches, { find = current.type(it) }, stepFind) { reportFind(matches.isNotEmpty()); find = null }
                }
            }
        }
        // Measured with the keyboard and navigation bar under it, so the last message clears them too.
        Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { composerHeight = it.height }
            .imePadding().navigationBarsPadding()) {
            // A bot's own chat only: a group has no work of its own.
            if (bot.kind != "group") WorkCapsule(bot, stopping = workKey(bot.id) in state.busy, open = { details = DetailsRequest() },
                stop = { store.stopWork(bot.id, it.id) })
            // Nothing sent now could be read on the other side.
            val mismatch = state.mismatch
            if (mismatch != null) UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp))
            // An artifact's viewer has its own box for the same draft; two would overwrite each other.
            else if (viewing == null) MessageComposer(bot, chatState, store, onCall = if (state.voice == null && state.actualConnection is LinkState.Ready) startCall else null,
                onInterrupt = if (state.voice?.botId == bot.id && state.voice.state.phase == VoicePhase.Speaking) store::interruptVoice else null,
                replyTo = replyTo, cancelReply = { replyId = null; replyPart = null },
                queued = queuedMessages(state.chatEntries(bot), bot.isWorking),
                restoreReply = { replyId = it.id; replyPart = it.text.takeIf { _ -> it.part } })
        }
    }) {
        Transcript(bot, chatState, store, connect, PaddingValues(start = 16.dp, end = 16.dp, top = top + 60.dp,
            bottom = with(density) { composerHeight.toDp() } + 8.dp), indicatorTop = top + 50.dp, openRoutine = openRoutine, reply = { reply(it, null) }, selectText = { selecting = it },
            rewind = rewind, addFallback = { details = DetailsRequest.fallbacks(it.id) }, openArtifact = { viewing = it }, openCall = { callLine = it },
            openThread = { details = DetailsRequest(thread = it) },
            found = shown?.id, revealed = revealed?.first, findStep = findStep, openQuote = { reveal(it) },
            openMemberThread = { member, task -> details = DetailsRequest(botId = member, thread = task) })
    }
    NoticeDialog("Microphone access is off", micDenied, { micDenied = false },
        message = "Allow the microphone in Android settings to talk to your bot.") {
        listOf(DialogAction("Open settings") { openAppSettings(context) })
    }
    CodyncSheet(state.trace, { store.showTrace(false) }) {
        AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Trace))
        TraceView(bot, state)
    }
    CodyncSheet(details, { details = null }) { request ->
        val shown = state.bots.firstOrNull { it.id == (request.botId ?: bot.id) }
        // A card is in this chat: another bot's details (a group member's) have none to go to.
        if (shown != null) BotDetailsView(shown, request, state, store, openCard = { task: WorkTask -> details = null; store.openCard(bot.id, task) }.takeIf { shown.id == bot.id }) { viewing = it }
    }
    ArtifactLayer(viewing) { open ->
        state.bots.firstOrNull { it.id == open.botId }?.let { owner -> ArtifactViewer(open, owner, state, store) { viewing = null } }
    }
    CodyncSheet(selecting, { selecting = null }) { entry -> SelectTextSheet(entry.text) { selecting = null; reply(entry, it) } }
    RewindDialog(rewinding, store) { rewinding = null }
    CodyncSheet(callLine, { callLine = null }) { CallConversationView(bot.id, it, state, store) }
    CodyncSheet(app, { app = null; setupEntry = null }) { ComposioConnectSheet(it, state, store, setupEntry) { store.refreshPlugins() } }
    CodyncSheet(connector, { connector = null; setupEntry = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Chat, setupEntry) }
    }
}

/**
 * The stored-message reader both the chat and a thread's own chat give their rows ([LocalShowStoredMessage]): a tap
 * reads that one row and opens it in a sheet. The store's reader owns that read, so this only renders what it shows
 * and sends the tap on. One read at a time, so a second tap takes over from the first and a slow row cannot land
 * after a newer one; a row that cannot be read says why instead of doing nothing.
 */
@Composable internal fun StoredMessages(store: AppStore, content: @Composable () -> Unit) {
    val reader = remember(store) { store.storedMessageReader() }
    DisposableEffect(reader) { onDispose { reader.close() } }
    val text by reader.text.collectAsStateWithLifecycle()
    val open: (Entry) -> Unit = { entry -> reader.open(entry) }
    CompositionLocalProvider(LocalShowStoredMessage provides open) {
        content()
        CodyncSheet(text != null, { reader.dismiss() }) { StoredMessageSheet(text.orEmpty()) }
    }
}

/** One stored payload, opened from a stub. The string leaves memory when the sheet closes. */
@Composable private fun StoredMessageSheet(text: String) {
    // A very large message is laid out a few thousand characters at a time, not as one block.
    val ranges = remember(text) { text.storedChunkRanges() }
    Column {
        ModalHeader(tr("Stored message"))
        LazyColumn(Modifier.weight(1f).padding(horizontal = 20.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
            items(ranges) { range -> SelectionContainer { Text(text.substring(range), style = Type.body, color = Palette.text) } }
        }
    }
}

/** Characters of one stored message the sheet lays out together. */
internal const val STORED_CHUNK_CHARS = 4_000

/**
 * The ranges of [this] the sheet lays out one at a time: pieces of about [size] characters, each ending at a line break
 * where one comes in its second half. Only the piece on screen is copied out of the message.
 */
internal fun String.storedChunkRanges(size: Int = STORED_CHUNK_CHARS): List<IntRange> {
    require(size > 0) { "A chunk needs a size." }
    if (length <= size) return listOf(0 until length)
    val ranges = mutableListOf<IntRange>()
    var start = 0
    while (start < length) {
        if (length - start <= size) {
            ranges += start until length
            break
        }
        var end = start + size
        // Search only this piece's second half. Searching the whole string each time rescans every earlier line
        // on one huge line and makes the whole message quadratic.
        val lowestBreak = start + size / 2
        var i = end - 1
        while (i >= lowestBreak) {
            if (this[i] == '\n') { end = i + 1; break }
            i--
        }
        // Splitting a surrogate pair would break the emoji, so give the whole pair to the next piece.
        if (end < length && this[end - 1].isHighSurrogate() && this[end].isLowSurrogate()) {
            // A piece of one code unit cannot back off without emptying, so it keeps the pair instead.
            end = if (end - 1 > start) end - 1 else end + 1
        }
        ranges += start until end
        start = end
    }
    return ranges
}

/** The glass back button, the title (tapping it opens the bot's details; null: nothing to open) and the connection under it. */
@Composable private fun ChatHeader(bot: Bot, state: AppState, store: AppStore, openFind: () -> Unit, openDetails: (() -> Unit)?) {
    Box(Modifier.fillMaxWidth().statusBarsPadding().padding(top = 6.dp).padding(horizontal = 16.dp).height(44.dp)) {
        Box(Modifier.align(Alignment.CenterStart)) { GlassBackButton { store.openBot(state.backTo) } }
        val label = tr("{name}, view details").replace("{name}", bot.name)
        val tap = if (openDetails == null) Modifier else Modifier.plainButton(action = openDetails).semantics { contentDescription = label }
        Box(Modifier.align(Alignment.Center).then(tap)) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                    BotAvatar(bot, state.bots, 22.dp)
                    Text(bot.name, style = Type.system(13f).semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                ConnectionSubtitle(state, devServerSummary(bot.devServers))
            }
        }
        Row(Modifier.align(Alignment.CenterEnd), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            HeaderButton("magnifyingglass", "Find in conversation", action = openFind)
            // The corner is the computer: it pulses while this bot is operating it (watch, then take over).
            val screen = state.screen
            if (screen != null) {
                val operating = screen.agentBot == bot.id
                ComputerButton(operating, Modifier) { store.openScreen(bot.id.takeIf { operating }) }
            }
        }
    }
}

/** Find in the open conversation (iOS `FindBar`): the text, where the shown match stands, previous / next and close. */
@Composable private fun FindBar(find: ConversationFind, matches: List<ConversationFind.Match>, type: (String) -> Unit,
    step: (Boolean) -> Unit, close: () -> Unit) {
    Row(Modifier.padding(horizontal = 12.dp).fillMaxWidth().glass(Capsule()).padding(start = 6.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        SearchField(find.query, type, Modifier.weight(1f), "Find in conversation", autoFocus = true) { step(true) }
        val label = find.label(matches, tr("No results"))
        if (label.isNotEmpty()) Text(label, Modifier.padding(horizontal = 4.dp), style = Type.footnote.monospacedDigit,
            color = if (matches.isEmpty()) Palette.attention else Palette.secondary, maxLines = 1)
        IconButton("Previous match", "chevron.up", enabled = matches.isNotEmpty()) { step(false) }
        IconButton("Next match", "chevron.down", enabled = matches.isNotEmpty()) { step(true) }
        IconButton("Close", "xmark", action = close)
    }
}

@Composable private fun ComputerButton(operating: Boolean, modifier: Modifier, action: () -> Unit) {
    val pulse by rememberInfiniteTransition(label = "Operating").animateFloat(1f, 0.35f,
        infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "Pulse")
    HeaderButton("desktopcomputer", "Computer", modifier, Modifier.graphicsLayer { alpha = if (operating) pulse else 1f }, action = action)
}

/** The link to the computer: route icon (or a spinner) and a word, then what the bot keeps running. */
@Composable private fun ConnectionSubtitle(state: AppState, summary: DevServerSummary) {
    val servers = when (summary) {
        DevServerSummary.None -> null
        DevServerSummary.Starting -> tr("Starting")
        DevServerSummary.Failed -> tr("Failed to start")
        is DevServerSummary.Running -> summary.text
    }
    val style = Type.system(10f).medium
    val description = listOfNotNull(state.hostName, connectionDescription(state), servers).joinToString(", ")
    Row(Modifier.clearAndSetSemantics { contentDescription = description }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.width(12.dp), contentAlignment = Alignment.Center) {
            when (val link = state.connection) {
                LinkState.Connecting -> Spinner(8.dp)
                is LinkState.Ready -> Symbol(if (link.route == HostRoute.Relay) "cloud" else "wifi", size = 11.dp, tint = Palette.secondary)
                else -> Symbol("wifi.slash", size = 11.dp, tint = Palette.secondary)
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(connectionLabel(state), style = style, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (servers != null) {
                Text("·", style = style, color = Palette.secondary)
                if (summary == DevServerSummary.Starting) Spinner(8.dp)
                Text(servers, style = style.monospacedDigit, color = if (summary == DevServerSummary.Failed) Palette.danger else Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/**
 * [bot]'s chat. What voice calls carried shows in each call's conversation instead. A stubbed reply whose `final` the
 * walk could not read stays a chat row (its flag cannot place it), but one that says it is not final is the bot's
 * narration, which the working indicator shows rather than the transcript.
 */
internal fun AppState.chatEntries(bot: Bot) = entries.filter {
    it.botId == bot.id && (it.isChat || (it.isStoredStub && it.kind == "agent" && it.data["final"] == null))
}.hidingCalls()

/** [bot]'s rows. A call's message that failed to send stays here, to be sent again; messages waiting behind the bot's
 *  work show above the composer instead; routines' run lines only while [routineRuns] (Show routine runs). */
private fun AppState.chatItems(bot: Bot, routineRuns: Boolean) =
    chatItems(chatEntries(bot).filter { routineRuns || !it.isRoutineStatus }, pending.filter { it.botId == bot.id && (it.call == null || it.status == SendStatus.Failed) }, busy = bot.isWorking)

/** The messages: all this phone has, earlier ones from the computer near the top, following the newest. */
@Composable private fun Transcript(bot: Bot, state: AppState, store: AppStore, connect: ConnectionRequestActions, padding: PaddingValues,
    indicatorTop: Dp, openRoutine: (String) -> Unit, reply: (Entry) -> Unit, selectText: (Entry) -> Unit, rewind: ((Entry) -> Unit)?,
    addFallback: (Bot) -> Unit, openArtifact: (OpenArtifact) -> Unit,
    openCall: (String) -> Unit, openThread: (String) -> Unit, found: String?, revealed: String?, findStep: Int, openQuote: (String) -> Unit,
    openMemberThread: (String, String) -> Unit) {
    // A member's line about a task it started in the group: that member's thread, as a plan notice opens its own; the
    // member's chat once the task left its work.
    fun openGroupTask(state: AppState, link: GroupTask) {
        val member = state.bots.firstOrNull { it.id == link.bot }?.let(state::withOlder)
        val target = link.target(member?.work) ?: return
        Analytics.capture(AnalyticsEvent.GroupTaskOpened(target == GroupTaskTarget.Thread))
        when (target) {
            GroupTaskTarget.Thread -> openMemberThread(link.bot, link.task)
            GroupTaskTarget.Chat -> store.openBot(link.bot)
        }
    }
    val entries = state.chatEntries(bot)
    val routineRuns by RoutineRuns.enabled.collectAsStateWithLifecycle()
    val items = state.chatItems(bot, routineRuns)
    val working = bot.isWorking(bot.id) && state.connection is LinkState.Ready
    // The ceiling counts rows the chat shows. Tool and thought rows stay in memory for Trace, but they do not fill it,
    // and neither do routines' run lines while Show routine runs is off: a page of them keeps the earlier row paging.
    val shown = entries.count { routineRuns || !it.isRoutineStatus }
    // The store's floor, which is windowFloor of the raw snapshot: a reserved card past the window's edge does not
    // pin it. Removal-filtered entries can be only that card, so a floor taken from them never moves and paging stops
    // while the store's floor keeps moving back. publishSnapshot writes floors before it publishes state.
    val floor = store.floors[bot.id] ?: Long.MAX_VALUE
    val more = Residency.needsEarlier(shown, bot.id in state.historyEnd)
    val details by ThinkingDetails.enabled.collectAsStateWithLifecycle()
    val list = rememberLazyListState()
    var settled by remember { mutableStateOf(false) }
    val paging = remember { EarlierPaging() }
    // Pull to refresh reconnects, like Reconnect in the roster's computer menu, until the link is back.
    // Find's shown match, else the card or quoted message brought into view: its row, after the earlier-messages row when
    // there is one. `revealed` is an entry id, and a user row is keyed by its nonce.
    val reveal = items.rowOf(found ?: revealed)?.let { ConversationReveal(items[it].id, it + if (more) 1 else 0, findStep) }
    val rows = remember(items) { items.arriving() }
    ConversationList(list, rows, rev = entries.lastOrNull()?.rev, working = working,
        padding = padding, refresh = store::refreshConnection, indicatorTop = indicatorTop,
        reveal = reveal, onOpened = { settled = true }) { arrivals ->
        if (more) item("earlier") {
            Box(Modifier.fillMaxWidth().padding(vertical = 14.dp).clearAndSetSemantics { contentDescription = "Loading earlier messages" },
                contentAlignment = Alignment.Center) { Spinner(14.dp) }
            // The list opens on the newest message, and this row is composed on that first frame. Page only after that
            // scroll has finished and the row is still showing: a short chat never scrolls, so the row staying up is the trigger.
            val loading = historyKey(bot.id) in state.busy
            val visible by remember { derivedStateOf { list.layoutInfo.visibleItemsInfo.any { it.key == "earlier" } } }
            LaunchedEffect(shown, floor, loading, settled, visible) {
                if (paging.ask(settled, visible, loading, shown, floor)) store.loadHistory(paging::failed)
            }
            // Scrolled far away, the list drops the row before it recomposes as hidden.
            DisposableEffect(paging) { onDispose(paging::left) }
        }
        // Shown while earlier messages may still load, as on the iPhone.
        if (items.isEmpty() && bot.conversation == null) item("intro") { IntroCard(bot, state) }
        items(items, key = { it.id }) { item ->
            // The message holding find's shown match is highlighted.
            RowIn(arrivals, item.id, item.mine) { Box(Modifier.background(if (item.id == found) Palette.attention.copy(alpha = 0.18f) else Color.Transparent)) {
            when (item) {
                is ChatItem.Separator -> TimeSeparator(item.at)
                is ChatItem.Message -> {
                    val routine = item.entry.data.text("routineId").takeIf { item.entry.kind == "notice" }
                    // `Planning · …` and `Working from plan · …` open the plan thread, in the bot's details.
                    val plan = item.entry.planLink.takeIf { item.entry.kind == "notice" && bot.kind != "group" }
                    if (plan != null) PlanNotice(item.entry.text, "list.bullet.clipboard") { openThread(plan.id) }
                    else if (routine != null) RoutineNotice(item.entry, item.runs, retrying = "retry:" + item.entry.id in state.busy,
                        retry = { store.retryRoutineRun(item.entry) }) { openRoutine(routine) }
                    else if (item.entry.kind == "notice" && item.entry.call != null) Box(Modifier.padding(top = 6.dp)) {
                        CallLineRow(item.entry) { openCall(item.entry.id) }
                    }
                    else ChatRow(item.entry, item.groupStart, bot, state, store, openTrace = { store.showTrace(true) },
                        // An update card takes the composer's place, so there's nothing to reply with.
                        reply = if (item.entry.isReplyable && state.mismatch == null) { { reply(item.entry) } } else null,
                        selectText = if (state.supportsReplyPart) { { selectText(item.entry) } } else null, connect = connect,
                        rewind = rewind?.takeIf { item.entry.isRewindable }?.let { { it(item.entry) } },
                        addFallback = addFallback, openArtifact = openArtifact, openQuote = { id ->
                            // ponytail: only among the loaded messages, like a card; page back until it is found if
                            // `quote_opened` shows `found: false` often.
                            Analytics.capture(AnalyticsEvent.QuoteOpened(items.any { (it as? ChatItem.Message)?.entry?.id == id }))
                            openQuote(id)
                        }, openGroupTask = { link -> openGroupTask(state, link) })
                }
                is ChatItem.Pending -> PendingBubble(item.send, item.groupStart, state, store)
                is ChatItem.Conversation -> ConversationLinkRow(item.entries, state, store)
            }
            } }
        }
        if (working) item("working") { WorkingIndicator(bot, workingSteps(state.entries.filter { it.botId == bot.id }), details) }
    }
}
