package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentMode
import com.codync.android.core.LinkState
import com.codync.android.core.Login
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.RemoteFolder
import com.codync.android.core.ThreadPick
import com.codync.android.core.ThreadSetup
import com.codync.android.core.choosing
import com.codync.android.core.fill
import com.codync.android.core.pick
import com.codync.android.core.setup
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

// The page a thread starts from, the Threads tab's while a new one stands in it (the desktop's `ThreadStart`, iOS `NewThreadView`): a
// chat nothing was said in yet, with who it's with in the middle, the chat's box at the end, and over that who it is with, where it works
// and what it runs on (NewThreadPills.kt), each as the last thread started here had it, so one can be sent without choosing.
// With a bot the model is that of its threads until one is picked; the bot's own setup (permissions…) stays. Without a bot it
// runs on the agent and model the panel picks (with its permission control), at first the last such thread's on that computer in
// its mode, else in the agent's Auto mode. Text only: the phones don't send files with a new thread.

/** What a thread can start with: one of the [bots], or without a bot one of the computers [plains]. A computer out of reach counts too, so ＋
 *  doesn't come and go with every connection. */
internal class ThreadStarts(val bots: List<WorkingBot>, val plains: List<AppState>) {
    val any: Boolean get() = bots.isNotEmpty() || plains.isNotEmpty()
}

/** What starts a thread among the bots of [roster] (no group, nor the box without a bot; iOS `threadBots`) and the computers [shown]: of
 *  those that start one without a bot, the connected ones alone where there are any (iOS `plainThreadStores`). */
@Composable internal fun threadStarts(roster: List<WorkingBot>, shown: List<AppState>): ThreadStarts {
    val able = shown.filter { it.startsThreadsWithoutBot && readySeats(it, Login("")).isNotEmpty() }
    return ThreadStarts(roster.filter { !it.bot.plain && it.bot.kind != "group" && it.state.startsThreads }, able.filter { it.isConnected }.ifEmpty { able })
}

private val AppState.isConnected: Boolean get() = actualConnection is LinkState.Ready

/** Claude Code where it's ready on [plain], else the first agent that is (the desktop's); no agent without one. */
@Composable private fun defaultAgent(plain: AppState?): ThreadPick {
    val seats = plain?.let { readySeats(it, Login("")) }.orEmpty()
    return ThreadPick((seats.firstOrNull { it.login == Login("claude") } ?: seats.firstOrNull())?.login ?: Login(""), ThreadSetup.Model())
}

/** The draft a new thread is written in, one per computer (it stays when the bot changes). */
internal const val NEW_THREAD_DRAFT = "thread/new"

private val AppStore.newThreadDraft: String get() = state.value.drafts[NEW_THREAD_DRAFT]?.text.orEmpty()

/**
 * The page a new thread starts from, on the tab as [tabs] say, with what [starts] has, at first as the last one was. [states]: every
 * computer. Sent, the thread takes the page's place ([beginThread]); a failure shows under the box and keeps the text. [typing]: the
 * box is to take the keyboard, once; [typed] hears that it did.
 */
@Composable internal fun NewThreadPage(app: AccountContext, starts: ThreadStarts, states: List<AppState>, accounts: AccountStore, tabs: ChatOnTabs, typing: Boolean,
    typed: () -> Unit) {
    if (LocalTabShown.current) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.NewThread))
    val plains = starts.plains
    // The bots it can be with now; with nothing connected yet the page opens as it will be.
    val offered = starts.bots.filter { it.state.isConnected }
    val able = if (offered.isEmpty() && plains.none { it.isConnected }) starts.bots else offered
    // Who it is with and where it works, once something was picked or typed; until then as the last one, while that can be.
    val picked = app.threads.picked
    val choice = picked?.takeIf { accounts.store(it.computerId) != null }
        ?: NewThreadChoice.first(app.lastNewThread, able.map { it.on }, able.firstOrNull { it.bot.lead }?.on, plains.map { it.computer.id })
    // The computer it starts on.
    val box = choice?.let { on -> states.firstOrNull { it.computer.id == on.computerId } }
    val store = choice?.let { accounts.store(it.computerId) }
    if (choice == null || box == null || store == null) return
    // Words in the box are for whom it showed as they were typed.
    val hasWords = box.drafts[NEW_THREAD_DRAFT]?.text?.isNotEmpty() == true
    LaunchedEffect(hasWords) { if (hasWords && picked == null) accounts.pickNewThread(choice) }
    // On another computer the words in the box go along, and what was typed for that one waits here.
    fun choose(next: NewThreadChoice) {
        val other = accounts.store(next.computerId)
        val words = store.newThreadDraft
        if (other != null && other !== store && words.isNotEmpty()) {
            store.editDraft(NEW_THREAD_DRAFT, other.newThreadDraft)
            other.editDraft(NEW_THREAD_DRAFT, words)
        }
        accounts.pickNewThread(next)
    }
    // Null for no bot, or for one that went away with its computer.
    val bot = starts.bots.firstOrNull { it.on == choice.bot }
    val plain = box.takeIf { choice.botId == null }
    // Without a bot, what it runs on and its mode: as the last one on that computer, until the user picks (iOS `NewThreadView`,
    // desktop `ThreadStart`).
    var lastPlain by remember(plain?.computer?.id) { mutableStateOf<ThreadSetup?>(null) }
    LaunchedEffect(plain?.computer?.id) { if (plain != null) lastPlain = store.lastPlainThread() }
    val agent = choice.plainPick(lastPlain, defaultAgent(plain))
    val approval = choice.plainApproval(lastPlain)
    fun pick(pick: ThreadPick, mode: ThreadSetup.Approval?) = choose(choice.copy(model = pick, approval = mode))
    val shown = bot?.bot?.pick(choice) ?: agent
    // On its way it goes as it was sent, so its choices can't change.
    val starting = startThreadKey(choice.botId) in box.busy
    val ready = (bot != null || plain != null && agent.login.backend.isNotEmpty()) && !starting
    var choosingModel by remember { mutableStateOf(false) }
    val opening = remember { BoxOpening() }
    OpensForBox(choosingModel, opening) { choosingModel = true }
    var failure by remember { mutableStateOf<String?>(null) }
    var composerHeight by remember { mutableIntStateOf(0) }
    var callHeight by remember { mutableIntStateOf(0) }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    // A chat's page: the button to the thread list over the stage, its top edge soft as the chat's.
    GlassStage(Modifier.fillMaxSize().background(Palette.background).semantics { testTagsAsResourceId = true }, chrome = {
            ScrollEdge(Edge.Top, top + 56.dp)
            TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
            Box(Modifier.padding(top = top + Space.s6, start = Space.s16)) { tabs.leading?.invoke() }
            Box(Modifier.padding(top = top + GLASS_HEADER_HEIGHT + Space.s4).onSizeChanged { callHeight = it.height }) { CallBarSlot() }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { composerHeight = it.height }.staysUnder(top + GLASS_HEADER_HEIGHT)
                .overTabs(tabs.room)) {
                tabs.requests()
                // Also while words wait: nobody sends them without seeing the folder.
                AnimatedVisibility(opening.isOpen || hasWords, enter = fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize),
                    exit = fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
                    CompositionLocalProvider(LocalBoxOpening provides opening) { BoxPillRow {
                        NewThreadWho(bot, offered, plains, choice, !starting, ::choose)
                        if (bot != null || plain != null) NewThreadWhere(plains, bot?.bot, box, store, choice, !starting, ::choose)
                    } }
                }
                ThreadComposer(box, store, NEW_THREAD_DRAFT, takesFiles = false, placeholder = tr("What should it work on?"), ready = ready,
                    modifier = Modifier.weight(1f, fill = false), typing = typing, typed = typed, opening = opening,
                    accessory = { written -> if (bot != null || plain != null) Box(Modifier.weight(1f, fill = false).waits(written)) {
                        NewThreadModel(box, store, shown, !starting) { choosingModel = true }
                    } },
                    running = BoxModel(modelChipName(box, store, shown.login, shown.model) ?: tr("Default"))) { message, _ ->
                    failure = null
                    val setup = if (choice.botId == null) ThreadSetup.plain(agent.login, choice.cwd ?: box.plainThreadFolder, agent.model.id, agent.model.options, approval)
                        else bot?.bot?.setup(choice, box.placesThreads)
                    accounts.beginThread(store, choice, message, setup?.body()) { failure = it }
                }
                failure?.let { Text(tr(it), Modifier.fillMaxWidth().padding(start = Space.s24, end = Space.s24, bottom = Space.s16), style = Type.caption, color = Palette.danger) }
            }
        }) {
            NewThreadIntro(bot, plain, agent.login, top + GLASS_HEADER_HEIGHT, callHeight, composerHeight, Modifier.fillMaxSize())
        }
    CodyncSheet(choosingModel, { choosingModel = false }) {
        // With a bot: the thread's model on the agent and login its threads start on, which stay.
        if (bot != null) ModelPanel(box, store, backend = shown.login.backend, loginProfile = shown.login.loginProfile, model = shown.model.id,
            options = shown.model.options, choose = { id, options -> choose(bot.bot.choosing(ThreadSetup.Model.of(id, options), choice)) },
            fast = null, setFast = null, bot = null, seats = readySeats(box, shown.login).filter { it.login == shown.login })
        else if (plain != null) ModelPanel(box, store, backend = agent.login.backend, loginProfile = agent.login.loginProfile, model = agent.model.id,
            options = agent.model.options, choose = { id, options -> pick(agent.copy(model = ThreadSetup.Model.of(id, options)), approval) },
            fast = null, setFast = null, bot = null, seats = readySeats(box, agent.login), mode = approval.let { if (it == null) AgentMode.AUTO else it.mode },
            setMode = { pick(agent, ThreadSetup.Approval(it)) },
            pickSeat = { pick(ThreadPick(it, ThreadSetup.Model()), approval.takeIf { _ -> it.backend == agent.login.backend }) })
    }
}

/**
 * Browse other folders for a new thread: with a bot, its computers on top (its own, then the other computers that let it
 * work in their files, which its `botComputers` lists), then the folders of the one picked. [pickHere] takes a folder
 * on [target], [pickRemote] one on another computer.
 */
@Composable internal fun ThreadFolderPicker(target: AppState, store: AppStore, botId: String?, start: String?, pickedComputer: String?,
    pickHere: (String) -> Unit, pickRemote: (RemoteFolder) -> Unit) {
    var others by remember(botId) { mutableStateOf(emptyList<String>()) }
    var on by remember(botId) { mutableStateOf(pickedComputer) }
    val online = target.actualConnection is LinkState.Ready
    // None without a bot, on a host without them, or when they can't be read: then only this computer's folders show.
    LaunchedEffect(botId, online) {
        if (botId == null || !online) return@LaunchedEffect
        try { others = store.botComputers(botId).folderComputers.map { it.computer } }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { android.util.Log.i("Codync", "Other computers failed: ${failure.message}") }
    }
    val row: (@Composable () -> Unit)? = if (others.isEmpty()) null else ({ ComputerChooser(target.hostName, others, on) { on = it } })
    val remoteOn = on?.takeIf { it in others }
    if (remoteOn == null || botId == null || row == null) FolderPicker(start, online, target.hostName, store::listDirs, store::selectWorkspace, row, pickHere)
    else RemoteFolderPicker(remoteOn, online, { path -> store.remoteBrowse(botId, remoteOn, path) }, row) { path ->
        pickRemote(RemoteFolder(remoteOn, path))
    }
}

/**
 * Who it's with: [bot], or without one the agent [login] runs on [plain]. In the middle between the page's bar, which ends at [bar], with a
 * call's bar [call] pixels high under it, and the box ([box] pixels from the page's end, 0 before that was measured), and only while the whole
 * of it has room there: a keyboard, a long message and large text can take that. TalkBack then finds its words in the page's bar: without a
 * bot, no choice over the box says the agent's name.
 */
@Composable private fun NewThreadIntro(bot: WorkingBot?, plain: AppState?, login: Login, bar: Dp, call: Int, box: Int, modifier: Modifier) {
    val name = bot?.bot?.name ?: plain?.let { backendName(it, login.backend) }
    val words = name?.let { fill(tr("New thread with {name}"), "name" to it) }
    var fits by remember { mutableStateOf<Boolean?>(null) }
    // It opens as it has room, and fades when that changes.
    val seen = fits?.let { animateFloatAsState(if (it) 1f else 0f, Motion.fade(), label = "Intro").value }
    Layout(listOf<@Composable () -> Unit>({
        // Clear of the bar and of the box, too.
        Column(Modifier.padding(horizontal = Space.s24, vertical = Space.s8), Arrangement.spacedBy(Space.s12), Alignment.CenterHorizontally) {
            if (bot != null) BotAvatar(bot.bot, bot.state.bots, 72.dp)
            else if (plain != null) AgentIcon(agentRegistry(plain, login.backend), 56.dp)
            if (words != null) Text(words, Modifier.semantics { heading() }, style = Type.title2.semibold, color = Palette.text, textAlign = TextAlign.Center)
        }
    }, {
        if (words != null) Box(Modifier.semantics { contentDescription = words; heading() })
    }), modifier) { (intro, spoken), page ->
        val whole = intro.single().measure(Constraints(maxWidth = page.maxWidth))
        val top = bar.roundToPx() + call
        val room = page.maxHeight - top - box
        val hasRoom = box > 0 && whole.height <= room
        if (box > 0) fits = hasRoom
        val alpha = seen ?: if (hasRoom) 1f else 0f
        // Beside the button at the bar's start. The page has no width yet while a wide window first finds its place.
        val start = (Space.s16 + HEADER_BUTTON + Space.s8).roundToPx()
        val line = spoken.singleOrNull()?.measure(Constraints.fixed((page.maxWidth - 2 * start).coerceAtLeast(0), HEADER_BUTTON.roundToPx()))
        layout(page.maxWidth, page.maxHeight) {
            if (alpha > 0f) whole.placeWithLayer((page.maxWidth - whole.width) / 2, top + (room - whole.height) / 2) { this.alpha = alpha }
            else line?.place(start, bar.roundToPx() - line.height)
        }
    }
}
