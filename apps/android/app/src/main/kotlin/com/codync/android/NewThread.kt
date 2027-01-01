package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.statusBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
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

// A thread the user starts from the Threads tab (the desktop's `ThreadStart`): a chat nothing was said in yet, pushed
// over the list, with who it's with in the middle, the chat's box at the end, and over that who it is with, where it works
// and what it runs on (NewThreadPills.kt), each as the last thread started here had it, so one can be sent without choosing.
// With a bot the model is that of its threads until one is picked; the bot's own setup (permissions…) stays. Without a bot it
// runs on the agent and model the panel picks (with its permission control), at first the last such thread's on that computer in
// its mode, else in the agent's Auto mode. Text only: the phones don't send files with a new thread.

/** The bots a thread can start with now (desktop `threadBots`): [roster]'s own bots, no group chats, on computers online that start threads. */
internal fun threadBots(roster: List<WorkingBot>): List<WorkingBot> = roster.filter { of ->
    !of.bot.plain && of.bot.kind != "group" && of.state.actualConnection is LinkState.Ready && of.state.startsThreads
}

/** Those of [shown] where a thread may start without a bot (desktop `plainStores`): online, with an agent ready. */
@Composable internal fun plainComputers(shown: List<AppState>): List<AppState> =
    shown.filter { it.actualConnection is LinkState.Ready && it.startsThreadsWithoutBot && readySeats(it, Login("")).isNotEmpty() }

/** Claude Code where it's ready on [plain], else the first agent that is (the desktop's); no agent without one. */
@Composable private fun defaultAgent(plain: AppState?): ThreadPick {
    val seats = plain?.let { readySeats(it, Login("")) }.orEmpty()
    return ThreadPick((seats.firstOrNull { it.login == Login("claude") } ?: seats.firstOrNull())?.login ?: Login(""), ThreadSetup.Model())
}

/** The draft a new thread is written in, one per computer (it stays when the bot changes). */
internal const val NEW_THREAD_DRAFT = "thread/new"

private val AppStore.newThreadDraft: String get() = state.value.drafts[NEW_THREAD_DRAFT]?.text.orEmpty()

/**
 * The page a new thread starts from, with one of [bots] or without one on one of [plains], at first as the [last] was. Sent, [opened]
 * puts the new thread's chat in its place (null: it had no thread in time; a bot's details open instead). A failure shows under the
 * box and keeps the text.
 */
@Composable internal fun NewThreadPage(bots: List<WorkingBot>, plains: List<AppState>, states: List<AppState>, last: NewThreadChoice?, accounts: AccountStore,
    back: () -> Unit, opened: (ThreadRef?) -> Unit) {
    // Who it is with and where it works, once the user picked; until then as the last one, while that can be.
    var picked by remember { mutableStateOf<NewThreadChoice?>(null) }
    val choice = picked?.takeIf { accounts.store(it.computerId) != null }
        ?: NewThreadChoice.first(last, bots.map { it.on }, bots.firstOrNull { it.bot.lead }?.on, plains.map { it.computer.id })
    // The computer it starts on.
    val box = choice?.let { on -> states.firstOrNull { it.computer.id == on.computerId } }
    val store = choice?.let { accounts.store(it.computerId) }
    // Nothing left to start a thread with.
    LaunchedEffect(box == null || store == null) { if (box == null || store == null) back() }
    if (choice == null || box == null || store == null) return
    // Words in the box are for whom it showed as they were typed.
    val typed = box.drafts[NEW_THREAD_DRAFT]?.text?.isNotEmpty() == true
    LaunchedEffect(typed) { if (typed && picked == null) picked = choice }
    // On another computer the words in the box go along, and what was typed for that one waits here.
    fun choose(next: NewThreadChoice) {
        val other = accounts.store(next.computerId)
        val words = store.newThreadDraft
        if (other != null && other !== store && words.isNotEmpty()) {
            store.editDraft(NEW_THREAD_DRAFT, other.newThreadDraft)
            other.editDraft(NEW_THREAD_DRAFT, words)
        }
        picked = next
    }
    // Null for no bot, or for one that went away with its computer.
    val bot = bots.firstOrNull { it.on == choice.bot }
    val plain = box.takeIf { choice.botId == null }
    // Without a bot, what it runs on, and the mode the last one started in, while on its agent (null: the agent's Auto mode).
    // Another computer starts from its own.
    val initial = defaultAgent(plain)
    var agent by remember(plain?.computer?.id) { mutableStateOf(initial) }
    var approval by remember(plain?.computer?.id) { mutableStateOf<ThreadSetup.Approval?>(null) }
    // It starts on what the last one without a bot did on that computer (while that can still run), unless the user picked
    // already (iOS `NewThreadView`, desktop `ThreadStart`).
    LaunchedEffect(plain?.computer?.id) {
        val setup = (if (plain == null) null else store.lastPlainThread()) ?: return@LaunchedEffect
        val ran = ThreadPick.lastOf(setup) ?: return@LaunchedEffect
        if (agent == initial) { agent = ran; approval = setup.approval }
    }
    val shown = bot?.bot?.pick(choice) ?: agent
    // On its way it goes as it was sent, so its choices can't change.
    val starting = startThreadKey(choice.botId) in box.busy
    val ready = (bot != null || plain != null && agent.login.backend.isNotEmpty()) && !starting
    var choosingModel by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var composerHeight by remember { mutableIntStateOf(0) }
    var left by remember { mutableStateOf(false) }
    DisposableEffect(Unit) { onDispose { left = true } }
    val density = LocalDensity.current
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    // A thread chat's page: glass Back over the stage, its top edge soft as the chat's.
    GlassStage(Modifier.fillMaxSize().background(Palette.background).semantics { testTagsAsResourceId = true }, chrome = {
            ScrollEdge(Edge.Top, top + 56.dp)
            Box(Modifier.padding(top = top + Space.s6, start = Space.s16)) { GlassBackButton(back) }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { composerHeight = it.height }.imePadding().navigationBarsPadding()) {
                BoxPillRow {
                    NewThreadWho(bots, plains, choice, !starting, ::choose)
                    if (bot != null || plain != null) {
                        NewThreadWhere(plains, bot?.bot, box, store, choice, !starting, ::choose)
                        NewThreadModel(box, store, shown, !starting) { choosingModel = true }
                    }
                }
                ThreadComposer(box, store, NEW_THREAD_DRAFT, takesFiles = false, accessory = {}, placeholder = tr("What should it work on?"), ready = ready) { message, _ ->
                    failure = null
                    val setup = if (choice.botId == null) ThreadSetup.plain(agent.login, choice.cwd ?: box.plainThreadFolder, agent.model.id, agent.model.options, approval)
                        else bot?.bot?.setup(choice, box.placesThreads)
                    store.startThread(choice.botId, message, setup?.body(), failed = { failure = it }) { ref ->
                        accounts.noteNewThread(choice)
                        // Left meanwhile: a draft written since on a page opened again stays, and nothing opens.
                        if (store.newThreadDraft == message) store.editDraft(NEW_THREAD_DRAFT, "")
                        if (!left) opened(ref)
                    }
                }
                failure?.let { Text(tr(it), Modifier.fillMaxWidth().padding(start = Space.s24, end = Space.s24, bottom = Space.s12), style = Type.caption, color = Palette.danger) }
            }
        }) {
            NewThreadIntro(bot, plain, agent.login,
                Modifier.fillMaxSize().padding(start = Space.s24, end = Space.s24, top = top + GLASS_HEADER_HEIGHT, bottom = with(density) { composerHeight.toDp() }))
        }
    CodyncSheet(choosingModel, { choosingModel = false }) {
        // With a bot: the thread's model on the agent and login its threads start on, which stay.
        if (bot != null) ModelPanel(box, store, backend = shown.login.backend, loginProfile = shown.login.loginProfile, model = shown.model.id,
            options = shown.model.options, choose = { id, options -> choose(bot.bot.choosing(ThreadSetup.Model.of(id, options), choice)) },
            fast = null, setFast = null, bot = null, seats = readySeats(box, shown.login).filter { it.login == shown.login })
        else if (plain != null) ModelPanel(box, store, backend = agent.login.backend, loginProfile = agent.login.loginProfile, model = agent.model.id,
            options = agent.model.options, choose = { id, options -> agent = agent.copy(model = ThreadSetup.Model.of(id, options)) },
            fast = null, setFast = null, bot = null, seats = readySeats(box, agent.login), mode = approval.let { if (it == null) AgentMode.AUTO else it.mode },
            setMode = { approval = ThreadSetup.Approval(it) },
            pickSeat = { if (it.backend != agent.login.backend) approval = null; agent = ThreadPick(it, ThreadSetup.Model()) })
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

/** Who it's with, in the page's middle: [bot], or without one the agent [login] runs on [plain]. */
@Composable private fun NewThreadIntro(bot: WorkingBot?, plain: AppState?, login: Login, modifier: Modifier) {
    val name = bot?.bot?.name ?: plain?.let { backendName(it, login.backend) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.s12, Alignment.CenterVertically), horizontalAlignment = Alignment.CenterHorizontally) {
        if (bot != null) BotAvatar(bot.bot, bot.state.bots, 72.dp)
        else if (plain != null) AgentIcon(agentRegistry(plain, login.backend), 56.dp)
        if (name != null) Text(fill(tr("New thread with {name}"), "name" to name), Modifier.semantics { heading() },
            style = Type.title2.semibold, color = Palette.text, textAlign = TextAlign.Center)
    }
}
