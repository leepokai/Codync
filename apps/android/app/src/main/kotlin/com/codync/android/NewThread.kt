package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.statusBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentMode
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.Login
import com.codync.android.core.RemoteFolder
import com.codync.android.core.ThreadPick
import com.codync.android.core.ThreadSetup
import com.codync.android.core.fill
import com.codync.android.core.folderName
import com.codync.android.core.threadsAgent
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

// The page a thread starts from, the Threads tab's while a new one stands in it (the desktop's `ThreadStart`, iOS `NewThreadView`): a
// chat nothing was said in yet, with who it's with in the middle and the chat's box under it, the bot, folder and model chips in its
// row (scrolled sideways where the row is too narrow for them). It opens on no bot, on the first computer the tab shows
// that starts one so, else on the lead bot. The folder chip lists the bot's projects (its default first) and its own
// folder, or without a bot a folder of its own (an older host: the computer's home folder), then Browse other folders:
// the folder picker, with the computer's recent folders and its folders to browse (with a bot, its computer row also lists
// the other computers it may read files on: a folder there is the thread's `setup.remote`). With a bot the model chip picks the
// thread's model and its settings on the agent the bot's threads start on (with Thread settings on its threads' agent); the
// bot's own setup (permissions…) stays. Without a bot it runs on the agent and model its chip picks (the model panel,
// with its permission control), at first in the last such thread's mode, else in the agent's Auto mode. Text only: the
// phones don't send files with a new thread.

/** What a thread can start with: one of the [bots], or without a bot the computer [plain]. A computer out of reach counts too, so ＋ doesn't
 *  come and go with every connection. */
internal class ThreadStarts(val bots: List<WorkingBot>, val plain: AppState?) {
    val any: Boolean get() = bots.isNotEmpty() || plain != null
}

/** What starts a thread among the bots of [roster] (no group, nor the box without a bot; iOS `threadBots`) and the computers [shown], of which
 *  one that is connected comes before the others (`plainThreadStore`). */
@Composable internal fun threadStarts(roster: List<WorkingBot>, shown: List<AppState>): ThreadStarts {
    val able = shown.filter { it.startsThreadsWithoutBot && readySeats(it, Login("")).isNotEmpty() }
    return ThreadStarts(roster.filter { !it.bot.plain && it.bot.kind != "group" && it.state.startsThreads },
        able.firstOrNull { it.actualConnection is LinkState.Ready } ?: able.firstOrNull())
}

/** Claude Code where it's ready on [plain], else the first agent that is (the desktop's); no agent without one. */
@Composable private fun defaultLogin(plain: AppState?): Login {
    val seats = plain?.let { readySeats(it, Login("")) }.orEmpty()
    return (seats.firstOrNull { it.login == Login("claude") } ?: seats.firstOrNull())?.login ?: Login("")
}

/** The draft a new thread is written in, one per computer (it stays when the bot changes). */
internal const val NEW_THREAD_DRAFT = "thread/new"

/** Who the user picked for a new thread: the [bot], by computer and id, or null for no bot. */
private class Pick(val bot: Pair<String, String>?)

/**
 * The page a new thread starts from, on the tab as [tabs] say. Sent, the thread takes its place ([beginThread]); a failure shows under the
 * box and keeps the text. [typing]: the box is to take the keyboard, once; [typed] hears that it did.
 */
@Composable internal fun NewThreadPage(starts: ThreadStarts, accounts: AccountStore, tabs: ChatOnTabs, typing: Boolean, typed: () -> Unit) {
    if (LocalTabShown.current) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.NewThread))
    val bots = starts.bots
    val plain = starts.plain
    // Until the user picks, no bot where it can be, else the lead.
    var picked by remember { mutableStateOf<Pick?>(null) }
    val lead = (bots.firstOrNull { it.bot.lead } ?: bots.firstOrNull())?.takeIf { plain == null }
    // The bot it's with, by computer and id; null for no bot.
    val partner = picked.let { if (it == null) lead?.let { of -> of.state.computer.id to of.bot.id } else it.bot }
    // Picked again when the computer that starts threads without a bot comes (or changes) while it's open.
    val initial = defaultLogin(plain)
    var login by remember(plain?.computer?.id) { mutableStateOf(initial) }
    var model by remember(plain?.computer?.id) { mutableStateOf<String?>(null) }
    var options by remember(plain?.computer?.id) { mutableStateOf(emptyMap<String, String>()) }
    // Without a bot, the mode the last one started in, while on its agent; null: the agent's Auto mode.
    var approval by remember(plain?.computer?.id) { mutableStateOf<ThreadSetup.Approval?>(null) }
    // Without a bot it starts on what the last one did on that computer (while that can still run), unless the user
    // picked already (iOS `NewThreadView`, desktop `ThreadStart`).
    LaunchedEffect(plain?.computer?.id) {
        val setup = plain?.let { accounts.store(it.computer.id) }?.lastPlainThread() ?: return@LaunchedEffect
        val last = ThreadPick.lastOf(setup) ?: return@LaunchedEffect
        if (model == null && options.isEmpty() && login == initial) {
            login = last.login; model = last.model.id; options = last.model.options; approval = setup.approval
        }
    }
    var choosingModel by remember { mutableStateOf(false) }
    // The folder it works in, a full path; null for the default (the bot's default project, or a folder of its own).
    // Another bot (or none), or another computer, starts from its own.
    var folder by remember(partner, plain?.computer?.id) { mutableStateOf<String?>(null) }
    // With a bot, a folder on another computer it may read files on, in place of [folder].
    var remote by remember(partner) { mutableStateOf<RemoteFolder?>(null) }
    var browsing by remember { mutableStateOf(false) }
    // With a bot, the model it runs on in place of the one its threads start on; null for that one.
    var botModel by remember(partner) { mutableStateOf<ThreadSetup.Model?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    // Null for no bot, or for one that went away with its computer.
    val bot = partner?.let { (computer, id) -> bots.firstOrNull { it.state.computer.id == computer && it.bot.id == id } }
    val target = if (partner == null) plain?.takeIf { login.backend.isNotEmpty() } else bot?.state
    val store = target?.let { accounts.store(it.computer.id) }
    // The computer whose box it writes in: the one it starts on, else any it could.
    val shown = target ?: plain ?: bots.firstOrNull()?.state
    val shownStore = shown?.let { accounts.store(it.computer.id) }
    // The folder it works in when none is picked: the bot's default project, else its own folder; without a bot null, a
    // folder of its own the computer makes, or on an older host its home folder.
    val fallback = if (bot != null) bot.bot.projects.firstOrNull() ?: bot.bot.cwd.ifEmpty { null }
        else if (plain?.threadFolders == true) null else plain?.home?.ifEmpty { null }
    // With a bot, the agent its threads start on (with Thread settings on the threads' agent), its model, and the one picked.
    val botAgent = bot?.bot?.threadsAgent
    val botDefault = botAgent?.let { ThreadSetup.Model.of(it) }
    val shownBotModel = botModel ?: botDefault
    if (shown == null || shownStore == null) return
    val sending = target != null && startThreadKey(bot?.bot?.id) in target.busy
    var composerHeight by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    // A chat's page: the button to the thread list over the stage, its top edge soft as the chat's.
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
            ScrollEdge(Edge.Top, top + 56.dp)
            TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
            Box(Modifier.padding(top = top + Space.s6, start = Space.s16)) { tabs.leading() }
            Box(Modifier.padding(top = top + GLASS_HEADER_HEIGHT + Space.s4)) { tabs.notices() }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { composerHeight = it.height }.overTabs(tabs.room)) {
                key(shown.computer.id) {
                    ThreadComposer(shown, shownStore, NEW_THREAD_DRAFT, takesFiles = false, placeholder = tr("What should it work on?"),
                        ready = store != null && !sending, typing = typing, typed = typed, accessory = {
                            Row(Modifier.weight(1f, fill = false).scrollsAcross(), verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
                                BotChip(bots, bot, partner == null, plain != null) { picked = Pick(it) }
                                if (target != null) FolderChip(bot?.bot, fallback, folder, remote,
                                    { folder = it.takeUnless { path -> path == fallback }; remote = null }) { browsing = true }
                                if (partner == null && plain != null)
                                    ModelChipLabel(agentRegistry(plain, login.backend), modelChipName(shown, shownStore, login, ThreadSetup.Model.of(model, options))) { choosingModel = true }
                                else if (bot != null && botAgent != null && shownBotModel != null)
                                    ModelChipLabel(agentRegistry(bot.state, botAgent.backend), modelChipName(shown, shownStore, botAgent.login, shownBotModel)) { choosingModel = true }
                            }
                        }) { message, clear ->
                        val starting = store ?: return@ThreadComposer
                        failure = null
                        val setup = if (partner == null && plain != null) ThreadSetup.plain(login, folder ?: fallback, model, options, approval).body()
                            else ThreadSetup.withBot(cwd = folder, model = botModel?.takeUnless { it == botDefault }, remote = remote)?.body()
                        accounts.beginThread(starting, bot?.bot?.id, message, setup, failed = { failure = it }, taken = clear)
                    }
                }
                failure?.let { Text(tr(it), Modifier.fillMaxWidth().padding(start = Space.s24, end = Space.s24, bottom = Space.s16), style = Type.caption, color = Palette.danger) }
            }
        }) {
            NewThreadIntro(bot, plain?.takeIf { partner == null }, login,
                Modifier.fillMaxSize().padding(start = Space.s24, end = Space.s24, top = top + GLASS_HEADER_HEIGHT, bottom = with(density) { composerHeight.toDp() }))
        }
    val plainStore = plain?.let { accounts.store(it.computer.id) }
    CodyncSheet(choosingModel, { choosingModel = false }) {
        if (partner == null) {
            if (plain != null && plainStore != null)
                ModelPanel(plain, plainStore, backend = login.backend, loginProfile = login.loginProfile, model = model, options = options,
                    choose = { m, o -> model = m; options = o }, fast = null, setFast = null, bot = null, seats = readySeats(plain, login),
                    mode = approval.let { if (it == null) AgentMode.AUTO else it.mode }, setMode = { approval = ThreadSetup.Approval(it) },
                    pickSeat = { if (it.backend != login.backend) approval = null; login = it; model = null; options = emptyMap() })
        } else if (bot != null && store != null && botAgent != null && shownBotModel != null) {
            // With a bot: the thread's model on the agent and login its threads start on, which stay.
            val botLogin = botAgent.login
            ModelPanel(bot.state, store, backend = botLogin.backend, loginProfile = botLogin.loginProfile, model = shownBotModel.id,
                options = shownBotModel.options, choose = { m, o -> botModel = ThreadSetup.Model.of(m, o) }, fast = null, setFast = null,
                bot = null, seats = readySeats(bot.state, botLogin).filter { it.login == botLogin }, pickSeat = {})
        }
    }
    if (target != null && store != null) CodyncSheet(browsing, { browsing = false }) {
        ThreadFolderPicker(target, store, bot?.bot?.id, (folder ?: fallback) ?: target.home.ifEmpty { null }, remote?.computer,
            pickHere = { path -> folder = path.takeUnless { it == fallback }; remote = null; browsing = false }) { picked ->
            remote = picked; folder = null; browsing = false
        }
    }
}

/**
 * Where the thread works, in the box's row: [bot]'s projects and its own folder (without a bot, the default [fallback]),
 * the one picked ([folder], null for [fallback]; or [remote], on another computer) when it isn't among them, then Browse
 * other folders ([browse]). [choose] takes a listed folder.
 */
@Composable private fun FolderChip(bot: Bot?, fallback: String?, folder: String?, remote: RemoteFolder?, choose: (String?) -> Unit, browse: () -> Unit) {
    val own = tr("Own folder")
    // The folder's name as the chip and its rows show it.
    fun title(path: String?): String = if (path == null || bot != null && path == bot.cwd && bot.managedWorkspace) own else folderName(path)
    val picked = folder ?: fallback
    val listed: List<String?> = if (bot != null) (bot.projects + listOfNotNull(bot.cwd.ifEmpty { null })).distinct() else listOf(fallback)
    // A folder on another computer reads `vps:app`, its computer before it.
    val shown = remote?.let { it.computer + ":" + folderName(it.path) } ?: title(picked)
    DropdownMenu({
        listed.map { path -> MenuItem(title(path), icon = "folder", selected = remote == null && picked == path, verbatim = true) { choose(path) } } +
            listOfNotNull(picked?.takeIf { remote == null && it !in listed }?.let { MenuItem(folderName(it), icon = "folder", selected = true, verbatim = true) }) +
            listOfNotNull(remote?.let { MenuItem(shown, icon = "network", selected = true, verbatim = true) }) +
            MenuItem("Browse other folders", icon = "folder", divider = true, action = browse)
    }, Modifier.semantics { testTagsAsResourceId = true }.testTag("thread-folder").semantics { stateDescription = shown }, label = tr("Workspace")) {
        ChipLabel {
            Symbol(if (remote != null) "network" else "folder", size = 14.dp, tint = Palette.secondary)
            // A folder's name keeps to a few words; the app's own ("Own folder") shows whole.
            Text(shown, if (shown == own) Modifier else Modifier.widthIn(max = Type.subheadline.ems(8)), style = Type.subheadline, color = Palette.secondary,
                maxLines = 1)
        }
    }
}

/**
 * Browse other folders for a new thread: with a bot, its computers on top (its own, then the other computers that let it
 * work in their files, which its `botComputers` lists), then the folders of the one picked. [pickHere] takes a folder
 * on [target], [pickRemote] one on another computer.
 */
@Composable private fun ThreadFolderPicker(target: AppState, store: AppStore, botId: String?, start: String?, pickedComputer: String?,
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

/** Who the thread is with, in the box's row: those of [bots] that can be reached now, then No bot where a computer can ([plainOn]); [choose]
 *  takes a bot by computer and id, or null. */
@Composable private fun BotChip(bots: List<WorkingBot>, bot: WorkingBot?, noBot: Boolean, plainOn: Boolean, choose: (Pair<String, String>?) -> Unit) {
    val several = bots.distinctBy { it.state.computer.id }.size > 1
    DropdownMenu({
        val offered = bots.filter { it.state.actualConnection is LinkState.Ready }
        offered.map { of -> MenuItem(of.bot.name, verbatim = true, detail = of.state.hostName.takeIf { several },
            selected = of === bot) { choose(of.state.computer.id to of.bot.id) } } +
            listOfNotNull(MenuItem("No bot", icon = "app.dashed", selected = noBot, divider = offered.isNotEmpty()) { choose(null) }.takeIf { plainOn })
    }, label = tr("Choose a bot")) {
        ChipLabel {
            if (bot != null) {
                BotAvatar(bot.bot, bot.state.bots, 18.dp, animated = false)
                Text(bot.bot.name, Modifier.widthIn(max = Type.subheadline.ems(12)), style = Type.subheadline, color = Palette.secondary, maxLines = 1)
            } else if (noBot) {
                Symbol("app.dashed", size = 18.dp, tint = Palette.secondary)
                Text(tr("No bot"), style = Type.subheadline, color = Palette.secondary)
            } else Text(tr("Choose a bot"), style = Type.subheadline, color = Palette.secondary)
        }
    }
}
