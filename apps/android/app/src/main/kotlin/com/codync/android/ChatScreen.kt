package com.codync.android

import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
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
 * How a chat or a thread stands on its tab (iOS `ChatOnTabs`): the [leading] button of its header, if any, the [room] the row of tabs
 * takes under it, the [notices] its page begins with, the [requests] over its box that wait for an answer, and whether the reader goes
 * back through it ([reading]), for which the row gives way. A page over the tab's own has no room to keep; [under] is the bot it was
 * opened from.
 */
internal data class ChatOnTabs(val leading: (@Composable () -> Unit)?, val room: Dp? = null, val under: String? = null,
    val notices: @Composable () -> Unit = {}, val requests: @Composable () -> Unit = {}, val reading: ReadingBack? = null)

/** The place of a page's box: 8 over the [room] of the row of tabs, into which reaches what the box keeps under itself, or without a row over
 *  what the system keeps there; over a keyboard in either. */
@Composable internal fun Modifier.overTabs(room: Dp?): Modifier =
    if (room == null) imePadding().navigationBarsPadding() else overKeyboard(room - Space.s8).padding(bottom = room - Space.s8)

/**
 * One endless conversation with a bot or a group, as iOS `ChatView`: only deliberate messages
 * show; tool calls and thinking unfold under the working indicator while a turn runs. `editGroup` opens a group's editor
 * (its details).
 */
@Composable internal fun ChatScreen(state: AppState, store: AppStore, editGroup: (Bot) -> Unit, tabs: ChatOnTabs? = null) {
    val open = state.selectedBot ?: return
    // Another bot at work gives a new `state` several times a second; the page and what it holds are kept as they are.
    val page = rememberUnchanged(state.chatPage(open))
    val bot = rememberUnchanged(page.bots.firstOrNull { it.id == open }) ?: return
    val latest = rememberUpdatedState(state)
    val edit by rememberUpdatedState(editGroup)
    key(state.contextId, state.generation, bot.id) { ChatView(bot, page, latest, store, tabs) { edit(it) } }
}

/** [state] holds this chat's rows alone ([chatPage]); [latest] is the whole computer, for the pages opened over the chat. */
@Composable private fun ChatView(bot: Bot, state: AppState, latest: State<AppState>, store: AppStore, tabs: ChatOnTabs?, editGroup: (Bot) -> Unit) {
    // Its tab stays alive behind another one, where nobody reads it.
    val onScreen = LocalTabShown.current
    if (onScreen) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Chat))
    // Nor is it read while the drawer covers it.
    val read = onScreen && !LocalStandsAside.current
    DisposableEffect(store, read) {
        if (read) store.showChat(bot.id)
        onDispose { if (read) store.hideChat(bot.id) }
    }
    val context = LocalContext.current
    // The bot's details sheet and the page it opens on.
    var details by remember(bot.id) { mutableStateOf<DetailsRequest?>(null) }
    val openRoutine = { id: String -> details = DetailsRequest(routineId = id) }
    // The artifact open full size, over the chat and its details.
    var viewing by remember(bot.id) { mutableStateOf<OpenArtifact?>(null) }
    LaunchedEffect(onScreen) { if (!onScreen) viewing = null }
    /** The voice call whose conversation is open (its line's entry id). */
    var callLine by remember(bot.id) { mutableStateOf<String?>(null) }
    // The approval card a needs-you task's row in the details led to, or the message a tapped quote quotes (an entry id),
    // and the find step it came at: brought into view once.
    var revealed by remember(bot.id) { mutableStateOf<Pair<String, Int>?>(null) }
    var micDenied by remember { mutableStateOf(false) }
    var setupEntry by rememberSaveable { mutableStateOf<String?>(null) }
    var app by remember { mutableStateOf<ComposioApp?>(null) }
    var connector by remember { mutableStateOf<MarketConnector?>(null) }
    val connect = remember { ConnectionRequestActions({ id, item -> setupEntry = id; app = item }, { id, item -> setupEntry = id; connector = item }) }
    val startCall = rememberStartVoice(bot.id, state, store) { micDenied = true }
    // Whether this phone is on a call with this bot, and hears it: no more of it, as how loud it is would draw the chat again each time.
    val call = LocalCall.current
    val here = ShownChat(state.computer.id, bot.id)
    val calling by remember(call, here) { derivedStateOf { call.value?.isWith(here) == true } }
    val hearing by remember(call, here) { derivedStateOf { call.value?.let { it.isSpeaking && it.isWith(here) } == true } }
    // "Talk to Codync" asked for a call here: taken even during a call, which goes on, so it can't start one after it, and never behind
    // another tab.
    LaunchedEffect(state.callRequest, onScreen) { if (onScreen && store.takeCallRequest(bot.id) && call.value == null) startCall() }
    ReadsInstalledSkills(state, store)
    // The view of all bots' work asked for this bot's details (a heading), or for one of its threads there (a row).
    LaunchedEffect(state.detailsRequest) { store.takeDetailsRequest(bot.id)?.let { if (bot.kind != "group") details = it } }
    val density = LocalDensity.current
    var noticesHeight by remember { mutableIntStateOf(0) }
    var composerHeight by remember { mutableIntStateOf(0) }
    val header = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + GLASS_HEADER_HEIGHT
    // Where the chat begins: under the header and the notices there.
    val top = header + with(density) { noticesHeight.toDp() }
    // The message the composer quotes, and the part of it the user selected (null: all of it), until it sends or this chat closes.
    var replyId by rememberSaveable(bot.id) { mutableStateOf<String?>(null) }
    var replyPart by rememberSaveable(bot.id) { mutableStateOf<String?>(null) }
    val replyTo = state.entries.firstOrNull { it.id == replyId }?.replyQuote(replyPart)
    val reply = { entry: Entry, part: String? -> replyId = entry.id; replyPart = part }
    // The message whose text is open to select a part of.
    var selecting by remember(bot.id) { mutableStateOf<Entry?>(null) }
    // The message a rewind waits to be confirmed for; a bot's own chat on a computer that rewinds offers it.
    var rewinding by remember(bot.id) { mutableStateOf<RewindTarget?>(null) }
    val rewind = { entry: Entry -> rewinding = RewindTarget(entry, bot.id, taskId = null, draftKey = bot.id) }.takeIf {
        bot.kind != "group" && state.rewinds
    }
    // The messages of another computer's group are read as the chat opens, and again once either link is back or gone.
    val owner = bot.ownedBy?.takeIf { state.actualConnection is LinkState.Ready && !it.isConnecting }
    LaunchedEffect(owner?.reach) { if (owner != null) store.readGroup(bot.id, owner) }
    // Find in the conversation: null while its bar is closed; each step bumps `findStep` to bring the match into view.
    var find by remember(bot.id) { mutableStateOf<ConversationFind?>(null) }
    var findStep by remember(bot.id) { mutableIntStateOf(0) }
    val reveal = { id: String -> findStep++; revealed = id to findStep }
    // A needs-you row (the details', or the view of all bots' work) asked for its card: brought into view once this chat
    // holds it, paged back for while the rows loaded don't (iOS `card(for:in:)`), again once a page the chat asked for
    // itself lands.
    val asked = state.cardRequest?.takeIf { it.first == bot.id }?.second
    val jump = state.conversationJump?.takeIf { it.first == bot.id }
    LaunchedEffect(jump, historyKey(bot.id) in state.busy) {
        if (jump != null && historyKey(bot.id) !in state.busy) store.pageToExchange(bot.id, jump.second) { reveal(it) }
    }
    val askedCard = asked?.let { task -> pendingCard(state.entries, task) }
    LaunchedEffect(askedCard?.id) { if (askedCard != null && store.takeCardRequest(bot.id, found = true)) { details = null; reveal(askedCard.id) } }
    LaunchedEffect(asked, historyKey(bot.id) in state.busy) { if (asked != null && askedCard == null) store.pageToCard(bot.id, asked) }
    val routineRuns by RoutineRuns.enabled.collectAsStateWithLifecycle()
    val matches = find?.let { ConversationFind.matches(findable(state.chatItems(bot, routineRuns)), it.query) }.orEmpty()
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
        ScrollEdge(Edge.Top, top + 34.dp)
        ScrollEdge(Edge.Bottom, with(density) { composerHeight.toDp() } + 4.dp, Modifier.align(Alignment.BottomCenter).comesDown(tabs?.reading))
        if (tabs?.room != null) TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter).comesDown(tabs.reading))
        val openTitle = { if (bot.kind == "group") editGroup(bot) else details = DetailsRequest() }
        ChatHeader(bot, state, store, tabs, openFind, openTitle.takeIf { bot.conversation == null })
        // The call and the find bar float over the chat under the header, as on iOS; the chat stays readable and usable.
        Box(Modifier.padding(top = header).onSizeChanged { noticesHeight = it.height }) { tabs?.notices?.invoke() }
        Column(Modifier.padding(top = top + Space.s4), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            CallBarSlot(chat = here)
            AnimatedVisibility(find != null,
                enter = fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { -it }, exit = fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { -it }) {
                find?.let { current ->
                    // Closing clears the highlight with the bar.
                    FindBar(current, matches, { find = current.type(it) }, stepFind) { reportFind(matches.isNotEmpty()); find = null }
                }
            }
        }
        // Measured with what is under it (a keyboard too), so the last message clears that as well.
        Column(Modifier.align(Alignment.BottomCenter).comesDown(tabs?.reading).fillMaxWidth().onSizeChanged { composerHeight = it.height }
            .staysUnder(header).overTabs(tabs?.room)) {
            tabs?.requests?.invoke()
            // A bot's own chat only: a group has no work of its own.
            if (bot.kind != "group") WorkCapsule(bot, stopping = workKey(bot.id) in state.busy, open = { details = DetailsRequest() },
                stop = { store.stopWork(bot.id, it.id) })
            BrowserCapsule(bot.id, bot.name, state, store)
            // Nothing sent now could be read on the other side.
            val mismatch = state.mismatch
            if (mismatch != null) UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(start = Space.s16, end = Space.s16, bottom = Space.s16))
            // An artifact's viewer has its own box for the same draft; two would overwrite each other.
            else if (viewing == null) MessageComposer(bot, state, store, onCall = if (!calling && bot.ownedBy == null && state.actualConnection is LinkState.Ready) startCall else null,
                onInterrupt = if (hearing) store::interruptVoice else null,
                replyTo = replyTo, cancelReply = { replyId = null; replyPart = null },
                queued = queuedMessages(state.chatEntries(), bot.isWorking),
                restoreReply = { replyId = it.id; replyPart = it.text.takeIf { _ -> it.part } }, modifier = Modifier.weight(1f, fill = false))
            if (mismatch == null && viewing == null && bot.conversation != null) {
                // The side it was opened over, else the first that is a bot here.
                val here = bot.members.filter { id -> state.bots.any { it.id == id } }
                val home = here.firstOrNull { it == tabs?.under } ?: here.firstOrNull()
                ConversationHeldCaption(bot, home?.let { { store.openBot(it) } })
            }
        }
    }) {
        Transcript(bot, state, store, connect, PaddingValues(start = Space.s16, end = Space.s16, top = top + Space.s10,
            bottom = with(density) { composerHeight.toDp() } + Space.s8), indicatorTop = top, reading = tabs?.reading, openRoutine = openRoutine, reply = { reply(it, null) }, selectText = { selecting = it },
            rewind = rewind, openSettings = { details = DetailsRequest.settings(it.id) }, openArtifact = { viewing = it }, openCall = { callLine = it },
            openThread = { id, opened -> store.openThread(bot, id) { opened?.let(Analytics::capture); details = DetailsRequest(thread = id) } },
            found = shown?.id, revealed = revealed?.first, findStep = findStep, openQuote = { reveal(it) },
            openMemberThread = { member, task -> details = DetailsRequest(botId = member, thread = task) })
    }
    NoticeDialog("Microphone access is off", micDenied, { micDenied = false },
        message = "Allow the microphone for Codync in Settings to talk to your bots.") {
        listOf(DialogAction("Open Android settings") { openAppSettings(context) })
    }
    CodyncSheet(details, { details = null }) { request ->
        val whole = latest.value
        val shown = whole.bots.firstOrNull { it.id == (request.botId ?: bot.id) }
        // A card is in this chat: another bot's details (a group member's) have none to go to.
        if (shown != null) BotDetailsView(shown, request, whole, store, openCard = { task: WorkTask -> details = null; store.openCard(bot.id, task) }.takeIf { shown.id == bot.id }) { viewing = it }
    }
    ArtifactLayer(viewing) { open ->
        val whole = latest.value
        whole.bots.firstOrNull { it.id == open.botId }?.let { owner -> ArtifactViewer(open, owner, whole, store) { viewing = null } }
    }
    CodyncSheet(selecting, { selecting = null }) { entry ->
        val replies = entry.isReplyable && state.supportsReplyPart
        SelectTextSheet(entry.sentText(translator()), if (replies) { part -> selecting = null; reply(entry, part) } else null)
    }
    RewindDialog(rewinding, store) { rewinding = null }
    CodyncSheet(callLine, { callLine = null }) { CallConversationView(bot.id, it, state, store) }
    CodyncSheet(app, { app = null; setupEntry = null }) { ComposioConnectSheet(it, state, store, setupEntry) { store.refreshPlugins() } }
    CodyncSheet(connector, { connector = null; setupEntry = null }) { ConnectorDetailSheet(it, state, store, ConnectorFrom.Chat, setupEntry) }
}

/** The button to the bot list or Back ([tabs]), the title (tapping it opens the bot's details; null: nothing to open) and the connection
 *  under it. */
@Composable private fun ChatHeader(bot: Bot, state: AppState, store: AppStore, tabs: ChatOnTabs?, openFind: () -> Unit, openDetails: (() -> Unit)?) {
    Box(Modifier.fillMaxWidth().statusBarsPadding().padding(top = Space.s6).padding(horizontal = Space.s16).height(44.dp)) {
        Box(Modifier.align(Alignment.CenterStart)) { tabs?.leading?.invoke() }
        val label = tr("{name}, view details").replace("{name}", bot.talkName)
        val tap = if (openDetails == null) Modifier else Modifier.plainButton(action = openDetails).semantics { contentDescription = label }
        // As wide as the buttons beside it leave, the same on both sides so it stays in the middle.
        val beside = if (state.screen == null) 52.dp else 104.dp
        // The bar is as tall as its buttons.
        Box(Modifier.align(Alignment.Center).padding(horizontal = beside).then(tap)) { FixedTextSize {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                    if ((bot.conversation?.sides?.size ?: 0) > 1) ConversationTitle(bot, state, Modifier.weight(1f, fill = false))
                    else {
                        BotAvatar(bot, state.bots, 22.dp)
                        Text(bot.name, Modifier.weight(1f, fill = false), style = Type.footnote.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        bot.ownedBy?.let { OnComputer(it) }
                    }
                    HeldLevel.of(bot.conversation?.level)?.let { HeldLevelMark(it) }
                }
                ConnectionSubtitle(state, devServerSummary(bot.devServers))
            }
        } }
        Row(Modifier.align(Alignment.CenterEnd), horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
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
    BackHandler(LocalTabShown.current, close)
    Row(Modifier.padding(horizontal = Space.s12).fillMaxWidth().glass(Capsule()).padding(start = Space.s6, end = Space.s4, top = Space.s4, bottom = Space.s4),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        SearchField(find.query, type, Modifier.weight(1f), "Find in conversation", autoFocus = true) { step(true) }
        val label = find.label(matches, tr("No results"))
        if (label.isNotEmpty()) Text(label, Modifier.padding(horizontal = Space.s4), style = Type.footnote.monospacedDigit,
            color = if (matches.isEmpty()) Palette.attention else Palette.secondary, maxLines = 1)
        IconButton("Previous match", "chevron.up", enabled = matches.isNotEmpty()) { step(false) }
        IconButton("Next match", "chevron.down", enabled = matches.isNotEmpty()) { step(true) }
        IconButton("Close", "xmark", action = close)
    }
}

@Composable private fun ComputerButton(operating: Boolean, modifier: Modifier, action: () -> Unit) {
    // No clock without a pulse: the chat stays on its tab, whatever is in front.
    val pulse = if (!operating) null else rememberInfiniteTransition(label = "Operating").animateFloat(1f, 0.35f,
        infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "Pulse")
    HeaderButton("desktopcomputer", "Computer", modifier, Modifier.graphicsLayer { alpha = pulse?.value ?: 1f }, action = action)
}

/** The link to the computer: route icon (or a spinner) and a word, then what the bot keeps running where all of it has room. */
@Composable private fun ConnectionSubtitle(state: AppState, summary: DevServerSummary) {
    val servers = when (summary) {
        DevServerSummary.None -> null
        DevServerSummary.Starting -> tr("Starting")
        DevServerSummary.Failed -> tr("Failed to start")
        is DevServerSummary.Running -> summary.text
    }
    val style = Type.mini.medium
    val description = listOfNotNull(state.hostName, tr(connectionDescription(state)), servers).joinToString(", ")
    Row(Modifier.clearAndSetSemantics { contentDescription = description }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
        Box(Modifier.width(12.dp), contentAlignment = Alignment.Center) {
            when (val link = state.connection) {
                LinkState.Connecting -> Spinner(8.dp)
                is LinkState.Ready -> Symbol(if (link.route == HostRoute.Relay) "cloud" else "wifi", size = 11.dp, tint = Palette.secondary)
                else -> Symbol("wifi.slash", size = 11.dp, tint = Palette.secondary)
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(tr(connectionLabel(state)), style = style, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (servers != null) Row(Modifier.goneWithoutRoom(whole = true), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                Text("·", style = style, color = Palette.secondary)
                if (summary == DevServerSummary.Starting) Spinner(8.dp)
                Text(servers, style = style.monospacedDigit, color = if (summary == DevServerSummary.Failed) Palette.danger else Palette.secondary, maxLines = 1)
            }
        }
    }
}

/** [bot]'s chat. What voice calls carried shows in each call's conversation instead. */
private fun AppState.chatEntries() = entries.filter { it.isChat }.hidingCalls()

/** [bot]'s rows. A call's message that failed to send stays here, to be sent again; messages waiting behind the bot's
 *  work show above the composer instead; routines' run lines only while [routineRuns] (Show routine runs). With thinking
 *  [details] on, what led to each answer is a line under it where several bots answer. */
private fun AppState.chatItems(bot: Bot, routineRuns: Boolean, details: Boolean = false) =
    // Another computer's group shows only while that one can be read.
    chatItems(chatEntries().filter { bot.ownedBy?.isHere != false }.filter { routineRuns || !it.isRoutineStatus }, pending.filter { it.botId == bot.id && (it.call == null || it.status == SendStatus.Failed) }, busy = bot.isWorking,
        steps = if (details && bot.kind == "group") stepsByAnswer(entries) else emptyMap())

/** The messages: all this phone has, earlier ones from the computer near the top, following the newest. */
@Composable private fun Transcript(bot: Bot, state: AppState, store: AppStore, connect: ConnectionRequestActions, padding: PaddingValues,
    indicatorTop: Dp, reading: ReadingBack?, openRoutine: (String) -> Unit, reply: (Entry) -> Unit, selectText: (Entry) -> Unit, rewind: ((Entry) -> Unit)?,
    openSettings: (Bot) -> Unit, openArtifact: (OpenArtifact) -> Unit,
    openCall: (String) -> Unit, openThread: (String, AnalyticsEvent?) -> Unit, found: String?, revealed: String?, findStep: Int, openQuote: (String) -> Unit,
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
    val entries = state.chatEntries()
    val routineRuns by RoutineRuns.enabled.collectAsStateWithLifecycle()
    val details by ThinkingDetails.enabled.collectAsStateWithLifecycle()
    val items = state.chatItems(bot, routineRuns, details)
    // What the rows are drawn from: a reply coming in changes its own row, not the state the others were handed.
    val around = rememberUnchanged(state.aroundRows())
    val current = rememberUpdatedState(items)
    val working = bot.isWorking(bot.id) && state.connection is LinkState.Ready
    // The ceiling counts rows the chat shows. Tool and thought rows stay in memory for the working indicator, but do not fill it,
    // and neither do routines' run lines while Show routine runs is off: a page of them keeps the earlier row paging.
    val shown = entries.count { routineRuns || !it.isRoutineStatus }
    val floor = state.entries.minOfOrNull { it.seq } ?: Long.MAX_VALUE
    val away = bot.ownedBy?.unreadable(translator())
    val more = away == null && Residency.needsEarlier(shown, bot.id in state.historyEnd)
    val list = rememberLazyListState()
    var settled by remember { mutableStateOf(false) }
    val paging = remember { EarlierPaging() }
    // Pull to refresh reconnects, like Reconnect in the roster's computer menu, until the link is back.
    // Find's shown match, else the card or quoted message brought into view: its row, after the earlier-messages row when
    // there is one. `revealed` is an entry id, and a user row is keyed by its nonce.
    val reveal = items.rowOf(found ?: revealed)?.let {
        ConversationReveal(items[it].id, it + if (more) 1 else 0, findStep, atTop = (items[it] as? ChatItem.Message)?.entry?.round != null)
    }
    val rows = remember(items) { items.arriving() }
    ConversationList(list, rows, rev = entries.lastOrNull()?.rev, working = working,
        padding = padding, refresh = store::refreshConnection, indicatorTop = indicatorTop,
        reveal = reveal, reading = reading, onOpened = { settled = true }) { arrivals ->
        if (more) item("earlier") {
            // A short chat shows it from its first frame on and never scrolls: it takes no room there, so nothing moves when
            // it leaves. A long one drops it on the way to its end, and the reader scrolls up to a new one.
            val takesRoom = remember { settled }
            val label = tr("Loading earlier messages")
            Box(Modifier.fillMaxWidth().padding(vertical = if (takesRoom) Space.s14 else 0.dp)
                .clearAndSetSemantics { contentDescription = label }, contentAlignment = Alignment.Center) { if (takesRoom) Spinner(14.dp) }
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
        if (away != null) item("intro") { GroupAwayCard(bot, state, away) }
        else if (items.isEmpty() && bot.conversation == null) item("intro") { IntroCard(bot, state) }
        items(items, key = { it.id }) { item ->
            // The message holding find's shown match is highlighted.
            RowIn(arrivals, item.id, item.mine) { Box(Modifier.background(if (item.id == found) Palette.findMatch else Color.Transparent)) {
            when (item) {
                is ChatItem.Separator -> TimeSeparator(item.at)
                is ChatItem.Message -> {
                    val routine = item.entry.data.text("routineId").takeIf { item.entry.kind == "notice" }
                    // `Planning · …` and `Working from plan · …` open the plan thread, in the bot's details.
                    val plan = item.entry.planLink.takeIf { item.entry.kind == "notice" && bot.kind != "group" }
                    // `Created bot …` opens the new bot's chat, while that bot is still here.
                    val made = item.entry.createdBotId?.let { id -> around.bots.firstOrNull { it.id == id && !it.deleted } }
                    if (plan != null) PlanNotice(item.entry.text, "list.bullet.clipboard") { openThread(plan.id, null) }
                    else if (routine != null) RoutineNotice(item.entry, item.runs, retrying = "retry:" + item.entry.id in around.busy,
                        retry = { store.retryRoutineRun(item.entry) }) { openRoutine(routine) }
                    else if (made != null) PlanNotice(item.entry.text, "text.bubble", "created-bot-notice") {
                        Analytics.capture(AnalyticsEvent.CreatedBotOpened)
                        store.openBot(made.id)
                    }
                    else if (item.entry.kind == "notice" && item.entry.call != null) Box(Modifier.padding(top = Space.s6)) {
                        CallLineRow(item.entry) { openCall(item.entry.id) }
                    }
                    else ChatRow(item.entry, item.groupStart, bot, around, store,
                        // An update card takes the composer's place, so there's nothing to reply with.
                        reply = if (item.entry.isReplyable && state.mismatch == null) { { reply(item.entry) } } else null,
                        selectText = { selectText(item.entry) }, connect = connect,
                        rewind = rewind?.takeIf { item.entry.isRewindable }?.let { { it(item.entry) } },
                        openSettings = openSettings, openArtifact = openArtifact, openQuote = { id ->
                            // ponytail: only among the loaded messages, like a card; page back until it is found if
                            // `quote_opened` shows `found: false` often.
                            Analytics.capture(AnalyticsEvent.QuoteOpened(current.value.any { (it as? ChatItem.Message)?.entry?.id == id }))
                            openQuote(id)
                        }, openGroupTask = { link -> openGroupTask(around, link) }, openAsker = { member, task ->
                            around.bots.firstOrNull { it.id == member }?.let { asker ->
                                store.openThread(asker, task) {
                                    Analytics.capture(AnalyticsEvent.OutsideThreadOpened(OutsideThreadKind.Question))
                                    openMemberThread(member, task)
                                }
                            }
                        })
                }
                is ChatItem.Pending -> PendingBubble(item.send, item.groupStart, around, store)
                is ChatItem.Conversation -> ConversationCapsuleRow(bot.id, item.entry, item.link, around, store)
                is ChatItem.Talks -> MoreRounds(bot.id, item.entries, around, store)
                is ChatItem.Steps -> StepsLine(item.entries)
                is ChatItem.Requests -> RequestRun(item.entries, state.hostName)
            }
            } }
        }
        if (working && away == null) item("working") {
            if (bot.answering.isEmpty()) WorkingIndicator(bot, workingSteps(state.entries), details) else AnsweringRows(bot, state.entries, details, around)
        }
    }
}
