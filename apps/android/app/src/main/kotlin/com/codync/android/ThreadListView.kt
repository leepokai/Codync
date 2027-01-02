package com.codync.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.LinkState
import com.codync.android.core.NO_BOT_GROUP
import com.codync.android.core.NotificationDot
import com.codync.android.core.TaskKind
import com.codync.android.core.ThreadGroupKind
import com.codync.android.core.ThreadGrouping
import com.codync.android.core.ThreadMark
import com.codync.android.core.ThreadOrigin
import com.codync.android.core.ThreadReference
import com.codync.android.core.ThreadRow
import com.codync.android.core.ThreadSections
import com.codync.android.core.WorkStatus
import com.codync.android.core.WorkTask
import com.codync.android.core.fill
import com.codync.android.core.folded
import com.codync.android.core.foldedPlans
import com.codync.android.core.inPlaces
import com.codync.android.core.mark
import com.codync.android.core.rows
import com.codync.android.core.threadMatches
import com.codync.android.core.threadSections
import com.codync.android.design.*
import com.kyant.shapes.RoundedRectangle

/** How long nobody touches the open list before it catches up with what came and moved meanwhile. */
private const val REST_MILLIS = 10_000L

/** How the thread list is laid out, kept on this device; and whether all of Recent shows. */
@Stable private class ThreadListLayout(private val context: Context) {
    var grouping by mutableStateOf(ThreadsLayout.grouping(context))
        private set
    var byActivity by mutableStateOf(ThreadsLayout.byActivity(context))
        private set
    var folded by mutableStateOf(ThreadsLayout.folded(context))
        private set
    var showsAll by mutableStateOf(false)

    /** One grouping at a time: none once the one that is on goes off. */
    fun group(by: ThreadGrouping, on: Boolean) {
        grouping = if (on) by else ThreadGrouping.None
        ThreadsLayout.setGrouping(context, grouping)
    }

    fun sortByActivity(on: Boolean) {
        byActivity = on
        ThreadsLayout.setByActivity(context, on)
    }

    fun toggle(key: String) {
        folded = if (key in folded) folded - key else folded + key
        ThreadsLayout.setFolded(context, folded)
    }
}

/** Where the list's rows lead: to the page beside it, which the [drawer] then makes way for. Stop and Cut in [ask] first, Rename asks for a [name]. */
private class ThreadRowActions(val accounts: AccountStore, private val drawer: Drawer, val ask: (WorkQuestion) -> Unit, val name: (Naming) -> Unit) {
    fun show(of: WorkingBot, task: WorkTask) = leave { accounts.show(of.thread(task)) }

    fun leave(open: () -> Unit) {
        drawer.close(DrawerEnd.Row)
        open()
    }

    /** Its thread; a task without one its bot's chat where it needs the user, else the bot's details. The box of threads without a bot has neither. */
    fun open(of: WorkingBot, task: WorkTask, store: AppStore) = when {
        task.thread != null -> show(of, task)
        of.bot.plain -> {}
        task.status == WorkStatus.NeedsYou -> leave { store.openChat(of.bot, task) }
        else -> leave { store.openDetails(of.bot.id) }
    }
}

/**
 * The thread list in the [drawer] (iOS `ThreadListView`): every task of [roster]'s bots as the filter menu lays them out ([threadListLines]),
 * under a bar like the bot list's. [chosen] shows on the page beside it; [start], none while no computer can, opens a new one there. What a
 * search finds, threads by title or bot, is flat and newest first.
 */
@Composable internal fun ThreadListView(app: AccountContext, account: () -> Unit, roster: List<WorkingBot>, shown: List<AppState>, filter: ComputerFilter,
    accounts: AccountStore, drawer: Drawer, chosen: ThreadReference?, start: (() -> Unit)?) {
    val context = LocalContext.current
    val layout = remember { ThreadListLayout(context) }
    val search = rememberDrawerSearch(drawer, DrawerList.Threads)
    var question by remember { mutableStateOf<WorkQuestion?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    val actions = remember(accounts, drawer) { ThreadRowActions(accounts, drawer, { question = it }, { naming = it }) }
    val sections = threadsInPlace(roster, shown, filter.hidden, layout, drawer.shows(DrawerList.Threads))
    val words = search.query.trim()
    LoadsFirstOlderThreads(shown, accounts)
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
        ScrollEdge(Edge.Top, top + 64.dp)
        DrawerHeader(app, account, "Threads", shown, search, "Search") {
            ComputerFilterHeader(filter.states, filter.hidden, filter.setHidden, filter.reconnect, filter.manage, layoutOptions(layout) + botStatusOption(shown, accounts))
            HeaderButton("magnifyingglass", "Search", action = search::open)
            HeaderButton("plus", "New thread", enabled = start != null) { start?.invoke() }
        }
    }) {
        val place = rememberLazyListState()
        if (words.isNotEmpty()) key(words) {
            // Each search from its top; the list is where it was once it ends.
            val found = threadMatches(roster, WorkingBot::bot, WorkingBot::key, words, WorkingBot::showsStatus).map { ThreadListLine.Row("found", it) }
            if (found.isEmpty()) EmptyState("magnifyingglass", "No results", Modifier.fillMaxSize())
            else ThreadLines(found, rememberLazyListState(), top, chosen, layout, actions)
        } else if (sections.rows.isNotEmpty()) {
            val lines = threadListLines(sections, layout.folded, counted = layout.grouping == ThreadGrouping.Status, layout.showsAll)
            ThreadLines(lines, place, top, chosen, layout, actions, sections.rows.size) { shown.forEach { accounts.store(it.computer.id)?.loadOlderThreads() } }
        } else NoThreads(waits = shown.any(AppState::awaitsBots), Modifier.fillMaxSize())
    }
    WorkQuestionDialogs(question) { question = null }
    NameDialog(naming, "Thread name", { naming = null })
}

private val WorkingBot.key: String get() = "${state.computer.id}/${bot.id}"
private val WorkingBot.showsStatus: Boolean get() = state.showsBotThreadStatus

/**
 * The threads as the [layout] puts them. While the list [isShown] they keep their places under the finger, what comes and moves shows once
 * nobody has touched it for a while, and only what the user changes at once.
 */
@Composable private fun threadsInPlace(roster: List<WorkingBot>, shown: List<AppState>, hidden: String, layout: ThreadListLayout, isShown: Boolean): ThreadSections<WorkingBot> {
    val held = remember { HeldRows<ThreadSections<WorkingBot>> { now, held -> now.inPlaces(held) } }
    var rests by remember { mutableIntStateOf(0) }
    LaunchedEffect(isShown) {
        if (isShown) while (true) {
            AppTouches.awaitIdle(REST_MILLIS)
            rests++
        }
    }
    val now = remember(roster, layout.grouping, layout.byActivity) {
        threadSections(roster, WorkingBot::bot, WorkingBot::key, { it.state.hostName }, layout.grouping, layout.byActivity, WorkingBot::showsStatus)
    }
    if (isShown) return held.inPlace(now, listOf(layout.grouping, layout.byActivity, hidden, shown.map { it.showsBotThreadStatus }, rests))
    held.release()
    return now
}

/** The first page of each computer's older threads, again whenever a computer starts them over. */
@Composable private fun LoadsFirstOlderThreads(shown: List<AppState>, accounts: AccountStore) {
    val unread = unreadOlderThreads(shown)
    LaunchedEffect(unread) { unread.forEach { accounts.store(it)?.loadOlderThreads() } }
}

/** The [shown] computers whose older threads the list has yet to read: none while its tab is hidden, where it stays composed and asks for nothing. */
@Composable internal fun unreadOlderThreads(shown: List<AppState>): List<String> = if (!LocalTabShown.current) emptyList() else
    shown.filter { it.wantsFirstOlderThreads && it.actualConnection is LinkState.Ready && threadKeepDays(it.hello) != null }.map { it.computer.id }

/** The filter menu's own options: how the threads are grouped, and beside that how each group's are ordered. */
private fun layoutOptions(layout: ThreadListLayout): List<MenuItem> {
    fun option(title: String, of: LayoutOption, on: Boolean, divider: Boolean = false, set: (Boolean) -> Unit) = layoutOption(title, on, divider) {
        Analytics.capture(AnalyticsEvent.ListLayoutChanged(LayoutList.Threads, of, it))
        set(it)
    }
    fun group(title: String, by: ThreadGrouping, of: LayoutOption) = option(title, of, layout.grouping == by) { layout.group(by, it) }
    return listOf(
        group("Group by folder", ThreadGrouping.Folder, LayoutOption.Folder),
        group("Group by bot", ThreadGrouping.Bot, LayoutOption.Bot),
        group("Group by computer", ThreadGrouping.Computer, LayoutOption.Computer),
        group("Group by status", ThreadGrouping.Status, LayoutOption.Status),
        option("Sort by last active", LayoutOption.Activity, layout.byActivity, divider = true, set = layout::sortByActivity),
    )
}

/**
 * *Show bot threads' status* (iOS `ThreadListView.botStatus`), for the shown online computers that keep it (hosts before it don't): the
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

/** [lines] under the bar, which ends [top] and its own height below the screen's; at their end [loadMore] asks for threads older than the [held] ones. */
@Composable private fun ThreadLines(lines: List<ThreadListLine>, place: LazyListState, top: Dp, chosen: ThreadReference?, layout: ThreadListLayout,
    actions: ThreadRowActions, held: Int = 0, loadMore: (() -> Unit)? = null) {
    val isShown = LocalTabShown.current
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    LazyColumn(Modifier.fillMaxSize(), place, PaddingValues(start = Space.s8, end = Space.s8, top = top + GLASS_HEADER_HEIGHT + Space.s6, bottom = bottom + Space.s24)) {
        // The list holds on to its first line: this one stays, so what comes in over the others shows.
        item("start") {}
        items(lines, key = ThreadListLine::key) { line ->
            val moves = Modifier.animateItem()
            when (line) {
                is ThreadListLine.Label -> if (line.count == null) RosterLabel(line.title, moves) else StatusLabel(line.title, line.count, moves)
                is ThreadListLine.Group -> GroupHeading(line, moves) { layout.toggle(line.group.key) }
                is ThreadListLine.Plans -> PlansHeading(line, moves) { layout.toggle(line.group.plansKey) }
                is ThreadListLine.Row -> ThreadRowItem(line, line.row.of.isIn(chosen, line.row.task), actions, moves)
                is ThreadListLine.Gap -> Spacer(moves.height(Space.s8))
                ThreadListLine.More -> Text(tr("Show more"), moves.plainButton { layout.showsAll = true }.inRow().wrapContentHeight(), style = Type.body, color = Palette.tertiary)
            }
        }
        // Not while Recent keeps rows back. Asked again each time some came, into a folded group too: the end may be in view still.
        if (loadMore != null && ThreadListLine.More !in lines) item("end") { LaunchedEffect(held, isShown) { if (isShown) loadMore() } }
    }
}

/** A row's place and height in the list, as wide as that. */
private fun Modifier.inRow() = fillMaxWidth().heightIn(min = 44.dp).padding(horizontal = Space.s12)

/** The face or symbol in a group's heading; the group's rows start under its name. */
private val GROUP_FACE = 18.dp
private val GROUP_INDENT = GROUP_FACE + Space.s8

/** A group's heading, which folds its rows ([toggle]); folded, it still shows the highest dot of the user's threads in it, else the highest status its rows show. */
@Composable private fun GroupHeading(line: ThreadListLine.Group, modifier: Modifier, toggle: () -> Unit) {
    val group = line.group
    val turn by animateFloatAsState(if (line.folded) -90f else 0f, Motion.layout(), label = "Chevron")
    val state = tr(if (line.folded) "Collapsed" else "Expanded")
    val folded = if (line.folded) group.folded else null
    LaunchedEffect(folded?.mark) { folded?.let { HeadingMarkReport.report(it.mark, it.from) } }
    // UI tests find the heading's mark by the heading.
    Row(modifier.plainButton(action = toggle).semantics { stateDescription = state; testTagsAsResourceId = true }
        .testTag(folded?.let { "heading-${it.mark.accessibilityId}" } ?: "heading").inRow(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        val first = group.rows.first().of
        when (group.kind) {
            // The box of threads without a bot is no bot: its group says so.
            ThreadGroupKind.Bot -> if (group.key == NO_BOT_GROUP) Symbol("app.dashed", size = GROUP_FACE, tint = Palette.secondary)
                else BotAvatar(first.bot, first.state.bots, GROUP_FACE, animated = false)
            ThreadGroupKind.Folder -> Symbol("folder", size = GROUP_FACE, tint = Palette.secondary)
            ThreadGroupKind.Routine -> Symbol("clock", size = GROUP_FACE, tint = Palette.secondary)
            ThreadGroupKind.Computer -> Symbol("desktopcomputer", size = GROUP_FACE, tint = Palette.secondary)
        }
        Text(if (group.verbatim) group.title else tr(group.title), Modifier.weight(1f), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        folded?.let { ThreadMarkView(it.mark) }
        Symbol("chevron.down", Modifier.rotate(turn), size = 14.dp, tint = Palette.tertiary)
    }
}

/** The small heading of a group's plans, which folds them; folded, it still says what is new in them, as a group's does. */
@Composable private fun PlansHeading(line: ThreadListLine.Plans, modifier: Modifier, toggle: () -> Unit) {
    val turn by animateFloatAsState(if (line.folded) -90f else 0f, Motion.layout(), label = "PlansChevron")
    val state = tr(if (line.folded) "Collapsed" else "Expanded")
    Row(modifier.fillMaxWidth().plainButton(action = toggle).semantics { heading(); stateDescription = state }
        .padding(start = Space.s12 + GROUP_INDENT, end = Space.s12, top = Space.s2, bottom = Space.s2), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        Text(tr("Plans"), style = Type.footnote, color = Palette.tertiary)
        if (line.folded) line.group.foldedPlans?.let { ThreadMarkView(it.mark) }
        Symbol("chevron.down", Modifier.rotate(turn), size = 11.dp, tint = Palette.tertiary)
    }
}

/**
 * One thread: the agent it runs on, its title (a routine's run: when it started) and its one mark at the end ([mark]: none for one a bot
 * started unless its computer shows bot threads' status). The one [chosen], which has a ground, and one with a dot have a heavier title.
 */
@Composable private fun ThreadRowItem(line: ThreadListLine.Row, chosen: Boolean, actions: ThreadRowActions, modifier: Modifier) {
    val row = line.row
    val (of, task) = row
    val store = actions.accounts.store(of.state.computer.id) ?: return
    val ground = if (chosen) Modifier.background(Palette.fieldStrong, RoundedRectangle(Radius.m)) else Modifier
    // The row is one element, so UI tests find its mark by the row.
    Row(modifier.then(ground).contextActions(onClick = { actions.open(of, task, store) }, items = threadRowMenu(of, task, store, actions))
        .semantics { testTagsAsResourceId = true; if (chosen) selected = true }.testTag(row.mark?.accessibilityId ?: "thread-row").inRow()
        .padding(start = if (line.under == null) 0.dp else GROUP_INDENT), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        // Its place is kept without one, so titles line up.
        Box(Modifier.size(16.dp)) { task.agentOf(of.bot)?.let { AgentIcon(agentRegistry(of.state, it), 16.dp) } }
        // In a group a heading says it.
        if (task.kind == TaskKind.Plan && line.under == null) {
            val plan = tr("Plan")
            Symbol("list.bullet.clipboard", Modifier.semantics { contentDescription = plan }, size = 13.dp, tint = Palette.secondary)
        }
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Text(if (line.under == ThreadGroupKind.Routine) appFormat().separator(task.createdAt) else task.title, Modifier.weight(1f, fill = false),
                style = if (chosen || task.dot != null) Type.body.semibold else Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            task.fallback?.let { FallbackMark(it.headBack) }
        }
        task.pr?.let { PullRowMark(it) }
        row.mark?.let { ThreadMarkView(it) }
    }
}

/** What touching and holding [task]'s row offers: what its bot's details do with it, too. */
@Composable private fun threadRowMenu(of: WorkingBot, task: WorkTask, store: AppStore, actions: ThreadRowActions): () -> List<MenuItem> {
    val (state, bot) = of.state to of.bot
    val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
    val uri = LocalUriHandler.current
    val switchBack = task.fallback?.let { fallback ->
        StatusAction(fill(tr("Switch back to {agent}"), "agent" to backendName(state, fallback.head.agent))) { store.switchBack(bot.id, task.id) }
    }
    return {
        threadMenuItems(task, bot, ThreadMenuActions(enabled = state.actualConnection is LinkState.Ready && workKey(bot.id) !in state.busy,
            openThread = { actions.show(of, task) }.takeIf { task.thread != null },
            openChat = { actions.leave { store.openChat(bot, task) } },
            rename = { actions.name(Naming("Rename thread", task.title) { store.renameWork(bot.id, task.id, it) }) }.takeIf { state.renamesThreads },
            routineRunsTalk = state.routineRunsTalk, openLink = { uri.open(it, OutboundLink.PullRequest) },
            run = { store.runWork(it, task, bot, actions.ask) { actions.leave { store.openDetails(bot.id, DetailsTab.Settings) } } },
            switchBack = switchBack, home = state.home) { clipboard.setPrimaryClip(ClipData.newPlainText("Codync", it)) })
    }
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
