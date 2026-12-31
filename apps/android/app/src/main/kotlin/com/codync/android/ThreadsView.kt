package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotOn
import com.codync.android.core.MERGED
import com.codync.android.core.ComputerSelection
import com.codync.android.core.LinkState
import com.codync.android.core.NotificationDot
import com.codync.android.core.NO_BOT_GROUP
import com.codync.android.core.OWN_FOLDER_GROUP
import com.codync.android.core.ThreadGroup
import com.codync.android.core.ThreadGroupKind
import com.codync.android.core.ThreadGrouping
import com.codync.android.core.ThreadMark
import com.codync.android.core.ThreadOrigin
import com.codync.android.core.ThreadRow
import com.codync.android.core.TaskKind
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.fill
import com.codync.android.core.folded
import com.codync.android.core.foldedPlans
import com.codync.android.core.mark
import com.codync.android.core.threadMatches
import com.codync.android.core.threadSections
import com.codync.android.design.*
import kotlinx.coroutines.flow.distinctUntilChanged

/** A bot in the Threads list, with its computer's state. */
internal class WorkingBot(val state: AppState, val bot: Bot) {
    val on: BotOn get() = BotOn(state.computer.id, bot.id)
}

/**
 * The bots of the computers the roster shows ([shown], in its order), each computer's in the order its roster shows them
 * (pinned, then section by section as [sectionOrder] has that computer's), a folded section's or computer's included; then
 * each of those computers' box of threads started without a bot, which the roster hides. Each bot's `work` holds its
 * computer's older threads it doesn't ([withOlder]), so the list, search and a thread's page treat them as its own.
 */
internal fun threadRoster(shown: List<AppState>, merged: List<String>?, sectionOrder: (String) -> List<String>): List<WorkingBot> =
    rosterBots(shown, merged, sectionOrder) +
        shown.mapNotNull { state -> state.bots.firstOrNull { it.plain && !it.deleted }?.let { WorkingBot(state, state.withOlder(it)) } }

/** Each computer's bots as its roster shows them; with Group by computer off ([merged]: the saved interleaving), the one merged list's. */
private fun rosterBots(shown: List<AppState>, merged: List<String>?, sectionOrder: (String) -> List<String>): List<WorkingBot> {
    if (merged == null || shown.size < 2) return shown.flatMap { state ->
        shownBots(roster(state.bots), sectionOrder(state.computer.id)).map { WorkingBot(state, state.withOlder(it)) }
    }
    val all = MergedList(shown, merged)
    val states = shown.associateBy { it.computer.id }
    return shownBots(all.bots, sectionOrder(MERGED)).mapNotNull { bot ->
        all.owner(bot)?.let { states[it.computerId] }?.let { WorkingBot(it, it.withOlder(bot)) }
    }
}

/** The rows of Recent shown before "Show more" (desktop `SHOWN_RECENT`). */
private const val SHOWN_RECENT = 8

/** A page pushed over the Threads list. */
internal sealed interface ThreadsRoute

/** A thread open over the Threads tab: [computerId]'s bot [botId]'s (or its box without a bot's) task [taskId]. */
internal data class ThreadRef(val computerId: String, val botId: String, val taskId: String) : ThreadsRoute

/** The page a new thread starts from, which its thread chat replaces once sent. */
internal data object NewThreadRoute : ThreadsRoute

/**
 * The Threads tab, the desktop's Threads list: every task of [roster]'s bots, what needs the user first, then the plans, then the groups the
 * list's options make (folders and routines' runs, a group per bot, or one per computer), then the rest under Recent,
 * newest first, the last of it on demand. A row is a thread's title and one mark for how it stands; a group's heading folds
 * it (on this device). Tapping a row a thread has or had pushes its thread chat over the list ([open], which [openThread]
 * sets and clears); one with no thread that needs the user opens the chat at its card, any other the bot's details (the
 * box of threads without a bot: nothing, the desktop's). Touching and holding a row offers what its bot's details do.
 * The header's + pushes the page a new thread starts from, which the thread's chat replaces once it starts.
 */
@Composable internal fun ThreadsView(app: AccountContext, account: () -> Unit, roster: List<WorkingBot>, filter: ComputerFilter, accounts: AccountStore,
    bottomInset: Dp, open: ThreadsRoute?, openThread: (ThreadsRoute?) -> Unit) {
    val bots = threadBots(roster)
    val shown = ComputerSelection(filter.states.map { it.computer.id }, filter.hidden).shown.mapNotNull { id -> filter.states.firstOrNull { it.computer.id == id } }
    val plains = plainComputers(shown)
    // A thread that starts once its page was left opens nowhere.
    val current by rememberUpdatedState(open)
    // The threads a thread's plan links opened over it (iOS pushes them the same way): Back returns to the one before.
    var linked by remember(open) { mutableStateOf(emptyList<ThreadRef>()) }
    val back = { if (linked.isEmpty()) openThread(null) else linked = linked.dropLast(1) }
    NavStack(listOfNotNull<Any>(ThreadsPage, open) + linked, key = {
        when (it) {
            is ThreadRef -> "${it.computerId}/${it.botId}/${it.taskId}"
            NewThreadRoute -> "new"
            else -> "threads"
        }
    }, pop = back) { page ->
        when (page) {
            is ThreadRef -> ThreadPage(page, roster, accounts, openLinked = { bot, task ->
                val stack = listOfNotNull(open as? ThreadRef) + linked
                linked = openPlanLink(bot, task, stack, page.copy(taskId = task)).drop(1)
            }, back = back)
            NewThreadRoute -> NewThreadPage(bots, plains, filter.states, app.lastNewThread, accounts, back = { openThread(null) }) { if (current == NewThreadRoute) openThread(it) }
            else -> ThreadsList(app, account, roster, filter, accounts, bottomInset, shown, bots.isNotEmpty() || plains.isNotEmpty(), openThread)
        }
    }
}

private data object ThreadsPage

/** A thread chat pushed over the list, with its bot's details over it on demand (the desktop's panel). */
@Composable private fun ThreadPage(ref: ThreadRef, roster: List<WorkingBot>, accounts: AccountStore, openLinked: (Bot, String) -> Unit, back: () -> Unit) {
    val of = roster.firstOrNull { it.state.computer.id == ref.computerId && it.bot.id == ref.botId }
    val store = accounts.store(ref.computerId)
    // Its computer or bot gone meanwhile: nothing to show.
    LaunchedEffect(of == null || store == null) { if (of == null || store == null) back() }
    if (of == null || store == null) return
    var details by remember(ref) { mutableStateOf<DetailsRequest?>(null) }
    var viewing by remember(ref) { mutableStateOf<OpenArtifact?>(null) }
    // It draws over the whole app, so it closes with the tab, as a sheet does (a notification opens another bot's chat on the Bots tab).
    val onScreen = LocalTabShown.current
    LaunchedEffect(onScreen) { if (!onScreen) viewing = null }
    // The box of threads without a bot has no details.
    ThreadChat(of.bot, ref.taskId, of.state, store, inDetails = false, openDetails = if (of.bot.plain) null else { request -> details = request },
        openArtifact = { viewing = it }, openThread = { openLinked(of.bot, it) }, back = back, openChat = { store.openChat(of.bot, it) })
    CodyncSheet(details, { details = null }) { request ->
        BotDetailsView(of.bot, request, of.state, store, openCard = null) { viewing = it }
    }
    ArtifactLayer(viewing) { open -> ArtifactViewer(open, of.bot, of.state, store) { viewing = null } }
}

@Composable private fun ThreadsList(app: AccountContext, account: () -> Unit, roster: List<WorkingBot>, filter: ComputerFilter, accounts: AccountStore, bottomInset: Dp,
    shown: List<AppState>, startsThreads: Boolean, openThread: (ThreadsRoute) -> Unit) {
    val context = LocalContext.current
    var grouping by remember { mutableStateOf(ThreadsLayout.grouping(context)) }
    var byActivity by remember { mutableStateOf(ThreadsLayout.byActivity(context)) }
    var folded by remember { mutableStateOf(ThreadsLayout.folded(context)) }
    var more by remember { mutableStateOf(false) }
    var question by remember { mutableStateOf<WorkQuestion?>(null) }
    // A thread renamed from its row's menu.
    var naming by remember { mutableStateOf<Naming?>(null) }
    // The search field is open, and what it finds threads by.
    // Saveable: kept while a page pushed over the list is open, so Back returns to the search, as on iOS.
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    fun track(option: LayoutOption, on: Boolean) = Analytics.capture(AnalyticsEvent.ListLayoutChanged(LayoutList.Threads, option, on))
    fun group(by: ThreadGrouping, option: LayoutOption) = layoutOption(groupTitle(by), grouping == by) { on ->
        track(option, on)
        grouping = if (on) by else ThreadGrouping.None
        ThreadsLayout.setGrouping(context, grouping)
    }
    val options = listOf(
        group(ThreadGrouping.Folder, LayoutOption.Folder), group(ThreadGrouping.Bot, LayoutOption.Bot), group(ThreadGrouping.Computer, LayoutOption.Computer),
        group(ThreadGrouping.Status, LayoutOption.Status),
        // Beside the grouping: how the rows of each group are ordered.
        layoutOption("Sort by last active", byActivity, divider = true) { track(LayoutOption.Activity, it); byActivity = it; ThreadsLayout.setByActivity(context, it) },
    ) + botStatusOption(shown, accounts)
    val botStatus = { of: WorkingBot -> of.state.showsBotThreadStatus }
    val sections = threadSections(roster, { it.bot }, { "${it.state.computer.id}/${it.bot.id}" }, { it.state.hostName }, grouping, byActivity, botStatus)
    val line: @Composable (ThreadRow<WorkingBot>, String, Dp, Boolean) -> Unit = { row, label, indent, planMark -> ThreadLine(row, label, indent, planMark, accounts, { question = it }, { naming = it }, openThread) }
    val scroll = rememberScrollState()
    ReturnsToStart { scroll.animateScrollTo(0) }
    OlderThreadsPaging(roster, accounts, scroll, more)
    // The Bots tab's stage: the list scrolls under the glass header, softly blurred at the top.
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
        ScrollEdge(Edge.Top, top + 64.dp)
        // The Bots tab's header: the title over how the shown computers are connected, then the computers to show, Search and New thread.
        val summary = connectionSummary(shown)
        ListHeader({ AccountSwitcherButton(app, account) }, tr("Threads"), TitleLine.Words(summary.filled(tr(summary.template))), searching, query, { query = it }, { searching = false; query = "" },
            Modifier.statusBarsPadding()) {
            ComputerFilterHeader(filter.states, filter.hidden, filter.setHidden, filter.reconnect, filter.manage, options)
            HeaderButton("magnifyingglass", "Search") { searching = true }
            if (startsThreads) HeaderButton("plus", "New thread") { openThread(NewThreadRoute) }
        }
    }) {
        // An empty search keeps the list, as on the iPhone.
        if (searching && query.isNotBlank()) {
            ThreadSearchResults(threadMatches(roster, { it.bot }, query, botStatus), top + GLASS_HEADER_HEIGHT + Space.s6, bottomInset, line)
            return@GlassStage
        }
        if (roster.none { it.bot.work.isNotEmpty() }) {
            EmptyState("checklist", "No threads right now", Modifier.fillMaxSize(), message = "Tasks your bots work on show up here.")
            return@GlassStage
        }
        Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(start = Space.s20, end = Space.s20, top = top + GLASS_HEADER_HEIGHT + Space.s14, bottom = bottomInset),
            verticalArrangement = Arrangement.spacedBy(Space.s16)) {
            // Grouped by status, each heading also counts its threads.
            val counted = grouping == ThreadGrouping.Status
            if (sections.needsYou.isNotEmpty()) ThreadSection("Needs you", sections.needsYou.size.takeIf { counted }) {
                for (row in sections.needsYou) line(row, row.task.title, 0.dp, true)
            }
            for ((group, rows) in sections.byStatus) ThreadSection(group.title(bots = false), rows.size) {
                for (row in rows) line(row, row.task.title, 0.dp, true)
            }
            for (kind in ThreadGroupKind.entries) {
                val mine = sections.groups.filter { it.kind == kind }
                if (mine.isNotEmpty()) ThreadSection(kindTitle(kind)) {
                    for (group in mine) ThreadGroupRows(group, folded, line) { key ->
                        folded = if (key in folded) folded - key else folded + key
                        ThreadsLayout.setFolded(context, folded)
                    }
                }
            }
            if (sections.recent.isNotEmpty()) ThreadSection("Recent") {
                val shown = if (more) sections.recent else sections.recent.take(SHOWN_RECENT)
                for (row in shown) line(row, row.task.title, 0.dp, true)
                if (sections.recent.size > shown.size) Text(tr("Show more"), Modifier.fillMaxWidth().plainButton { more = true }.padding(vertical = Space.s10),
                    style = Type.body, color = Palette.tertiary)
            }
        }
    }
    WorkQuestionDialogs(question) { question = null }
    NameDialog(naming, "Thread name", { naming = null })
}

/**
 * Reads the older threads of [roster]'s computers while the list's tab shows ([LocalTabShown]): each one's first page once its link
 * is up, then the next page of every one with more each time the list scrolls to its end (or "Show more" shows the rest).
 */
@Composable private fun OlderThreadsPaging(roster: List<WorkingBot>, accounts: AccountStore, scroll: ScrollState, showingAll: Boolean) {
    val active = LocalTabShown.current
    val states = roster.map { it.state }.distinctBy { it.computer.id }
    val unread = if (active) states.filter { it.wantsFirstOlderThreads && it.actualConnection is LinkState.Ready && threadKeepDays(it.hello) != null }
        .map { it.computer.id } else emptyList()
    LaunchedEffect(unread) { unread.forEach { accounts.store(it)?.loadOlderThreads() } }
    val paged by rememberUpdatedState(states.filter { it.olderThreads?.more == true }.map { it.computer.id })
    LaunchedEffect(active, scroll, showingAll) {
        if (!active) return@LaunchedEffect
        snapshotFlow { !scroll.canScrollForward }.distinctUntilChanged().collect { atEnd ->
            if (atEnd) paged.forEach { accounts.store(it)?.loadOlderThreads() }
        }
    }
}

/** Search's threads, flat and newest first, as the list draws its rows. */
@Composable private fun ThreadSearchResults(rows: List<ThreadRow<WorkingBot>>, topInset: Dp, bottomInset: Dp, line: @Composable (ThreadRow<WorkingBot>, String, Dp, Boolean) -> Unit) {
    if (rows.isEmpty()) {
        EmptyState("magnifyingglass", "No results", Modifier.fillMaxSize())
        return
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = Space.s20, end = Space.s20, top = topInset + Space.s8, bottom = bottomInset)) {
        for (row in rows) line(row, row.task.title, 0.dp, true)
    }
}

private fun groupTitle(by: ThreadGrouping) = when (by) {
    ThreadGrouping.Bot -> "Group by bot"
    ThreadGrouping.Computer -> "Group by computer"
    ThreadGrouping.Status -> "Group by status"
    else -> "Group by folder"
}

private fun kindTitle(kind: ThreadGroupKind) = when (kind) {
    ThreadGroupKind.Folder -> "Folders"
    ThreadGroupKind.Routine -> "Routines"
    ThreadGroupKind.Bot -> "Bots"
    ThreadGroupKind.Computer -> "Computers"
}

/** A section of the list under [title], and with [count] how many threads it has (Group by status's headings). */
@Composable private fun ThreadSection(title: String, count: Int? = null, rows: @Composable () -> Unit) {
    Column {
        Row(Modifier.fillMaxWidth().padding(bottom = Space.s4).semantics(mergeDescendants = true) { heading() }, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            Text(tr(title), Modifier.weight(1f), style = Type.caption, color = Palette.tertiary)
            if (count != null) Text("$count", style = Type.caption, color = Palette.tertiary)
        }
        rows()
    }
}

/**
 * *Show bot threads' status* (iOS `ThreadsTab.botStatus`), for the shown online computers that keep it (hosts before it don't): the
 * computer keeps it, so it reaches every device of the account.
 */
private fun botStatusOption(shown: List<AppState>, accounts: AccountStore): List<MenuItem> {
    val keepers = shown.filter { it.actualConnection is LinkState.Ready && botThreadStatus(it.hello) != null }
    if (keepers.isEmpty()) return emptyList()
    val on = keepers.all { it.showsBotThreadStatus }
    return listOf(MenuItem("Show bot threads' status", selected = on, divider = true, keepsOpen = true,
        detail = "Working, needs-you and failed marks on threads your bots started") {
        keepers.forEach { accounts.store(it.computer.id)?.setBotThreadStatus(!on) }
    })
}

/** Reports `threads_heading_mark` once per app session: a folded heading shows coral, from the thread [from]. */
private object HeadingMarkReport {
    private var reported = false

    fun report(mark: ThreadMark, from: ThreadRow<WorkingBot>) {
        val coral = mark == ThreadMark.Status(WorkStatus.Failed) || mark == ThreadMark.Dot(NotificationDot.Failed)
        // Counted only once its computer's hello says whether bot threads' status shows.
        if (reported || !coral || from.of.state.hello == null) return
        reported = true
        Analytics.capture(AnalyticsEvent.ThreadsHeadingMark(from.task.origin ?: ThreadOrigin.Bot, from.of.state.showsBotThreadStatus))
    }
}

/** A group's rows start under its name, beside the face in its heading. */
private val GROUP_FACE = 18.dp
private val GROUP_INDENT = GROUP_FACE + Space.s8

/** A group's heading, which folds its rows; folded, it still shows the highest dot of the user's threads in it, else the highest status its rows show. A routine's runs read by when they started. */
@Composable private fun ThreadGroupRows(group: ThreadGroup<WorkingBot>, foldedKeys: Set<String>, line: @Composable (ThreadRow<WorkingBot>, String, Dp, Boolean) -> Unit,
    toggle: (String) -> Unit) {
    val folded = group.key in foldedKeys
    val turn by animateFloatAsState(if (folded) -90f else 0f, Motion.layout(), label = "Chevron")
    val first = group.rows.first().of
    // The box of threads without a bot is no bot: its group says so.
    val plain = group.key == NO_BOT_GROUP
    // Folded, the highest dot of the threads the user started in it, else the highest status its rows show.
    val heading = if (folded) group.folded else null
    LaunchedEffect(heading?.mark) { heading?.let { HeadingMarkReport.report(it.mark, it.from) } }
    // UI tests find the heading's mark by the heading.
    Row(Modifier.fillMaxWidth().plainButton(action = { toggle(group.key) }).semantics { testTagsAsResourceId = true }
        .testTag(heading?.let { "heading-${it.mark.accessibilityId}" } ?: "heading").padding(vertical = Space.s8), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        when (group.kind) {
            ThreadGroupKind.Bot -> if (plain) Symbol("app.dashed", size = GROUP_FACE, tint = Palette.secondary)
                else BotAvatar(first.bot, first.state.bots, GROUP_FACE, animated = false)
            ThreadGroupKind.Folder -> Symbol("folder", size = 14.dp, tint = Palette.secondary)
            ThreadGroupKind.Routine -> Symbol("clock", size = 14.dp, tint = Palette.secondary)
            ThreadGroupKind.Computer -> Symbol("desktopcomputer", size = 14.dp, tint = Palette.secondary)
        }
        Text(if (group.verbatim) group.title else tr(group.title), Modifier.weight(1f), style = Type.subheadline.semibold, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
        heading?.let { ThreadMarkView(it.mark) }
        Symbol("chevron.down", Modifier.rotate(turn), size = 12.dp, tint = Palette.tertiary)
    }
    if (folded) return
    val format = appFormat()
    val named = { row: ThreadRow<WorkingBot> ->
        if (group.kind == ThreadGroupKind.Routine) format.separator(row.task.createdAt) else row.task.title
    }
    // Its plans first, apart above its other threads under a small Plans heading; their rows unmarked there.
    val plans = group.plans
    if (plans.isNotEmpty()) {
        val plansFolded = group.plansKey in foldedKeys
        val plansState = tr(if (plansFolded) "Collapsed" else "Expanded")
        val plansTurn by animateFloatAsState(if (plansFolded) -90f else 0f, Motion.layout(), label = "PlansChevron")
        Row(Modifier.fillMaxWidth().plainButton(action = { toggle(group.plansKey) }).padding(start = GROUP_INDENT, top = Space.s2, bottom = Space.s2)
            .semantics { heading(); stateDescription = plansState },
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
            Text(tr("Plans"), style = Type.caption, color = Palette.tertiary)
            // Folded, it still says what is new in its plans, as a folded group's heading does.
            if (plansFolded) group.foldedPlans?.let { ThreadMarkView(it.mark) }
            Symbol("chevron.down", Modifier.rotate(plansTurn), size = 9.dp, tint = Palette.tertiary)
        }
        if (!plansFolded) for (row in plans) line(row, named(row), GROUP_INDENT, false)
        // A small gap sets its other threads apart below.
        if (group.threads.isNotEmpty()) Spacer(Modifier.height(Space.s8))
    }
    for (row in group.threads) line(row, named(row), GROUP_INDENT, true)
}

/**
 * One thread: its title ([label], [indent]ed under a group's heading; a plan's clipboard first unless [planMark] is off, under a
 * group's Plans heading) and its one mark at the end ([mark]: none for one a bot started
 * unless its computer shows bot threads' status). Stop and Cut in [ask] first, Rename
 * asks for the name ([name]); its thread chat opens over the list ([openThread]).
 */
@Composable private fun ThreadLine(row: ThreadRow<WorkingBot>, label: String, indent: Dp, planMark: Boolean, accounts: AccountStore, ask: (WorkQuestion) -> Unit,
    name: (Naming) -> Unit, openThread: (ThreadRef) -> Unit) {
    val (of, task) = row
    val store = accounts.store(of.state.computer.id) ?: return
    val bot = of.bot
    val context = LocalContext.current
    val uri = LocalUriHandler.current
    val enabled = of.state.actualConnection is LinkState.Ready && workKey(bot.id) !in of.state.busy
    val showThread: () -> Unit = { if (task.thread != null) openThread(ThreadRef(of.state.computer.id, bot.id, task.id)) }
    val open = {
        when {
            task.thread != null -> showThread()
            bot.plain -> {}
            task.status == WorkStatus.NeedsYou -> store.openCard(bot.id, task)
            else -> store.openDetails(bot.id)
        }
    }
    val switchBack = task.fallback?.let { fallback ->
        StatusAction(fill(tr("Switch back to {agent}"), "agent" to backendName(of.state, fallback.head.agent))) { store.switchBack(bot.id, task.id) }
    }
    Row(Modifier.fillMaxWidth().heightIn(min = 40.dp).contextActions(onClick = open) {
        threadMenuItems(task, bot, ThreadMenuActions(enabled, openThread = showThread.takeIf { task.thread != null }, openChat = { store.openChat(bot, task) },
            rename = { name(Naming("Rename thread", task.title) { store.renameWork(bot.id, task.id, it) }) }.takeIf { of.state.renamesThreads },
            routineRunsTalk = of.state.routineRunsTalk,
            openLink = { url -> uri.open(url, OutboundLink.PullRequest) }, run = { store.runWork(it, task, bot, ask) { store.openDetails(bot.id, DetailsTab.Settings) } },
            home = of.state.home, copy = { text -> context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Codync", text)) },
            switchBack = switchBack))
    // The row is one element, so UI tests find its mark by the row.
    }.semantics { testTagsAsResourceId = true }.testTag(row.mark?.accessibilityId ?: "thread-row").padding(start = indent), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        // The coding agent it runs on; its place kept without one, so titles line up.
        Box(Modifier.size(16.dp)) { task.agentOf(bot)?.let { AgentIcon(agentRegistry(of.state, it), 16.dp) } }
        task.fallback?.let { FallbackMark(it.headBack) }
        if (task.kind == TaskKind.Plan && planMark) {
            val plan = tr("Plan")
            Symbol("list.bullet.clipboard", Modifier.semantics { contentDescription = plan }, size = 13.dp, tint = Palette.secondary)
        }
        Text(label, Modifier.weight(1f), style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        task.pr?.let { PullRowMark(it) }
        row.mark?.let { ThreadMarkView(it) }
    }
}

