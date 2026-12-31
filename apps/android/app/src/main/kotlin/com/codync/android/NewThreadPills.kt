package com.codync.android

import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.NewThreadChoice
import com.codync.android.core.RemoteFolder
import com.codync.android.core.ThreadPick
import com.codync.android.core.ThreadPlace
import com.codync.android.core.WorktreeMode
import com.codync.android.core.folderName
import com.codync.android.core.offersPlace
import com.codync.android.core.place
import com.codync.android.core.threadFolder
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

// The three choices over a new thread's box (iOS `NewThreadPills`): who it is with, where it works and what it runs on.

/**
 * Who a new thread is with: [bot] (null for no bot, or for one that went away with its computer). The menu has the [bots] it can be with
 * now, under their computer's name once they are on several, then No bot where one of [plains] can start one so. Another one starts from
 * its own folder, place and model.
 */
@Composable internal fun NewThreadWho(bot: WorkingBot?, bots: List<WorkingBot>, plains: List<AppState>, choice: NewThreadChoice,
    choose: (NewThreadChoice) -> Unit) {
    val none = tr("No bot")
    val said = bot?.bot?.name ?: none.takeIf { choice.botId == null }
    DropdownMenu({ whoRows(bots, plains, choice, choose) },
        Modifier.testTag("thread-who").semantics { said?.let { stateDescription = it } }, label = tr("Choose a bot")) {
        BoxPillLabel {
            if (bot != null) BotAvatar(bot.bot, bot.state.bots, 18.dp, animated = false)
            else if (choice.botId == null) Symbol("app.dashed", size = 16.dp, tint = Palette.secondary)
            // A bot's name keeps to a few words, so the choices beside it stay in sight.
            Text(said ?: tr("Choose a bot"), if (bot == null) Modifier else Modifier.widthIn(max = Type.subheadline.ems(8)), style = Type.subheadline,
                color = Palette.text, maxLines = 1)
        }
    }
}

private fun whoRows(bots: List<WorkingBot>, plains: List<AppState>, choice: NewThreadChoice, choose: (NewThreadChoice) -> Unit): List<MenuItem> = buildList {
    val computers = bots.groupBy { it.state.computer.id }.values
    for (own in computers) {
        val state = own.first().state
        if (computers.size > 1) add(MenuItem(state.hostName, icon = computerSymbol(state.hello?.text("device")), divider = true, enabled = false, verbatim = true))
        for (of in own) add(MenuItem(of.bot.name, selected = of.on == choice.bot, verbatim = true, logo = { BotAvatar(of.bot, of.state.bots, 24.dp, animated = false) }) {
            if (of.on != choice.bot) choose(NewThreadChoice(of.on.computerId, of.on.botId))
        })
    }
    val plain = plains.firstOrNull { it.computer.id == choice.computerId } ?: plains.firstOrNull() ?: return@buildList
    add(MenuItem("No bot", icon = "app.dashed", selected = choice.botId == null, divider = true) {
        if (choice.botId != null) choose(NewThreadChoice(plain.computer.id))
    })
}

/**
 * Where a new thread works, on [box]'s computer: without a [bot] that computer first, where several of [plains] can start one; the
 * folder (the bot's projects and its own, or one of the thread's own), any other through the picker; and in a git project of the bot
 * whether it gets a worktree.
 */
@Composable internal fun NewThreadWhere(plains: List<AppState>, bot: Bot?, box: AppState, store: AppStore, choice: NewThreadChoice, choose: (NewThreadChoice) -> Unit) {
    var browsing by remember { mutableStateOf(false) }
    val own = tr("Own folder")
    fun name(path: String?): String = if (path == null || bot != null && bot.managedWorkspace && path == bot.cwd) own else folderName(path)
    val fallback = if (bot == null) box.plainThreadFolder else bot.threadFolder.ifEmpty { null }
    val picked = choice.cwd ?: fallback
    // A folder on another computer reads `vps:app`, its computer before it.
    val title = choice.remote?.let { it.computer + ":" + folderName(it.path) } ?: name(picked)
    fun work(path: String?) = choose(choice.copy(cwd = path.takeUnless { it == fallback }, remote = null))
    // Without a bot: the computers that can start one so.
    val computers = if (bot != null || plains.size < 2) emptyList() else plains.map { state ->
        val on = state.computer.id == box.computer.id
        MenuItem(state.hostName, icon = computerSymbol(state.hello?.text("device")), selected = on, verbatim = true) { if (!on) choose(NewThreadChoice(state.computer.id)) }
    }
    val listed: List<String?> = if (bot == null) listOf(fallback) else (bot.projects + listOfNotNull(bot.cwd.ifEmpty { null })).distinct()
    val elsewhere = choice.remote != null || picked !in listed
    val folders = listed.mapIndexed { at, path ->
        MenuItem(name(path), icon = "folder", selected = !elsewhere && path == picked, divider = at == 0, verbatim = true) { work(path) }
    } + listOfNotNull(MenuItem(title, icon = if (choice.remote == null) "folder" else "network", selected = true, verbatim = true).takeIf { elsewhere }) +
        MenuItem("Browse other folders", icon = "folder") { browsing = true }
    val places = if (bot == null || !box.placesThreads || !bot.offersPlace(choice)) emptyList() else placeRows(bot, choice, choose)
    val inWorktree = places.isNotEmpty() && bot?.place(choice) == ThreadPlace.Worktree
    val said = listOfNotNull(box.hostName, title, tr("New worktree").takeIf { inWorktree }).joinToString(", ")
    DropdownMenu({ computers + folders + places }, Modifier.testTag("thread-folder").semantics { stateDescription = said }, label = tr("Workspace")) {
        BoxPillLabel {
            Symbol(if (choice.remote == null) computerSymbol(box.hello?.text("device")) else "network", size = 14.dp, tint = Palette.secondary)
            // A folder's name keeps to a few words; the app's own ("Own folder") shows whole.
            Text(title, if (title == own) Modifier else Modifier.widthIn(max = Type.subheadline.ems(8)), style = Type.subheadline, color = Palette.text, maxLines = 1)
            if (inWorktree) Symbol("arrow.triangle.branch", size = 12.dp, tint = Palette.secondary)
        }
    }
    CodyncSheet(browsing, { browsing = false }) {
        ThreadFolderPicker(box, store, bot?.id, picked ?: box.home.ifEmpty { null }, choice.remote?.computer,
            pickHere = { work(it); browsing = false }) { choose(choice.copy(cwd = null, remote = it)); browsing = false }
    }
}

/** In the project itself, or in a worktree of its own. Side by side is there only as the bot's own way, for the user to come back to. */
private fun placeRows(bot: Bot, choice: NewThreadChoice, choose: (NewThreadChoice) -> Unit): List<MenuItem> {
    val shown = bot.place(choice)
    // The bot's own way stays the bot's to say.
    fun pick(place: ThreadPlace?) = choice.copy(place = null).let { own -> choose(if (bot.place(own) == place) own else own.copy(place = place)) }
    val mode = WorktreeMode.SideBySide
    val offered = choice.remote == null && WorktreeMode.of(bot.worktreeMode) == mode
    return listOfNotNull(
        // Shorter than the setting's own line, which the iPhone's menu cuts after three.
        MenuItem(mode.title, icon = "square.split.2x1", selected = shown == null, divider = true, detail = "Its own worktree when another thread works here") { pick(null) }
            .takeIf { offered },
        MenuItem("Here", icon = "folder", selected = shown == ThreadPlace.Here, divider = !offered) { pick(ThreadPlace.Here) },
        MenuItem("New worktree", icon = "arrow.triangle.branch", selected = shown == ThreadPlace.Worktree) { pick(ThreadPlace.Worktree) },
    )
}

/** What a new thread runs on: its agent's logo and the model, which open the model panel ([open]). */
@Composable internal fun NewThreadModel(box: AppState, store: AppStore, shown: ThreadPick, open: () -> Unit) {
    val name = modelChipName(box, store, shown.login, shown.model) ?: tr("Default")
    BoxPill(tr("Model"), Modifier.semantics { stateDescription = name }, open) {
        AgentIcon(agentRegistry(box, shown.login.backend), 16.dp)
        Text(name, style = Type.subheadline, color = Palette.text, maxLines = 1)
    }
}

/**
 * Browse other folders for a new thread: with a bot, its computers on top (its own, then the other computers that let it
 * work in their files, which its `botComputers` lists), then the folders of the one picked. [pickHere] takes a folder
 * on [box]'s computer, [pickRemote] one on another.
 */
@Composable private fun ThreadFolderPicker(box: AppState, store: AppStore, botId: String?, start: String?, pickedComputer: String?,
    pickHere: (String) -> Unit, pickRemote: (RemoteFolder) -> Unit) {
    var others by remember(botId) { mutableStateOf(emptyList<String>()) }
    var on by remember(botId) { mutableStateOf(pickedComputer) }
    val online = box.actualConnection is LinkState.Ready
    // None without a bot, on a host without them, or when they can't be read: then only this computer's folders show.
    LaunchedEffect(botId, online) {
        if (botId == null || !online) return@LaunchedEffect
        try { others = store.botComputers(botId).folderComputers.map { it.computer } }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { android.util.Log.i("Codync", "Other computers failed: ${failure.message}") }
    }
    val row: (@Composable () -> Unit)? = if (others.isEmpty()) null else ({ ComputerChooser(box.hostName, others, on) { on = it } })
    val remoteOn = on?.takeIf { it in others }
    if (remoteOn == null || botId == null || row == null) FolderPicker(start, online, box.hostName, store::listDirs, store::selectWorkspace, row, pickHere)
    else RemoteFolderPicker(remoteOn, online, { path -> store.remoteBrowse(botId, remoteOn, path) }, row) { path ->
        pickRemote(RemoteFolder(remoteOn, path))
    }
}
