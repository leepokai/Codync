package com.codync.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.zIndex
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.codync.android.core.Bot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.LinkState
import com.codync.android.core.MERGED
import com.codync.android.core.MergedBot
import com.codync.android.core.NotificationDot
import com.codync.android.core.StatusGroup
import com.codync.android.core.computerOrders
import com.codync.android.core.fill
import com.codync.android.core.holds
import com.codync.android.core.mixesAgents
import com.codync.android.core.runningAgent
import com.codync.android.core.savedOrder
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * One block of the roster while the list shows it (a computer's bots, or with Group by computer off every computer's,
 * [MERGED]): its rows' and sections' drags and its section order (kept on this device), held in [orders] by [key], which
 * the Threads tab reads too.
 */
private class RosterBlock(private val context: Context, val key: String, private val orders: MutableMap<String, List<String>>) {
    val reorder = RosterReorder()
    val sections = ListReorder()
    var order: List<String>
        get() = orders[key].orEmpty()
        set(value) { orders[key] = value }

    init { if (key !in orders) orders[key] = SectionOrders.load(context, key) }

    /** Points the drags at [bots] (in their saved order; [rowKey] tells them apart; [group]: the status group each moves within) and their
     *  sections as [list] shows them under [prefix]. */
    fun sync(bots: List<Bot>, prefix: String, list: LazyListState, group: (Bot) -> StatusGroup?, rowKey: (Bot) -> String = Bot::id,
        save: (List<String>, refused: () -> Unit) -> Unit) {
        reorder.roster = bots
        reorder.key = rowKey
        reorder.group = group
        reorder.save = save
        sections.names = orderedSections(sectionNames(bots.filterNot { it.pinned }) +
            if (bots.any { !it.pinned && it.section == null }) listOf("") else emptyList(), order)
        sections.save = { order = it; sections.names = it; SectionOrders.save(context, key, it) }
        sections.position = { name ->
            val item = "$prefix:" + if (name.isEmpty()) "label:bots" else "section:$name"
            list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == item }?.offset?.toFloat() ?: 0f
        }
    }

    /** What the list draws under [scope], a drag under way included; [item]: a bot with its computer. */
    fun shown(scope: String, hidden: List<MergedBot>, item: (Bot) -> MergedBot?) =
        ListBlock(scope, reorder.shown(reorder.roster), item, sections.shown, sections.dragged != null, hidden, reorder.group)
}

/**
 * The bot list in the [drawer], as iOS `BotListView` draws it: every bot on every computer is a person you can message. What is
 * pinned on any computer stands on top. One computer shows a flat list; more get a heading each, which folds its bots and drags to
 * reorder the computers. [chosen]: the chat that shows beside it.
 */
@Composable internal fun BotListView(app: AccountContext, states: List<AppState>, accounts: AccountStore, drawer: Drawer, chosen: ShownChat?,
    account: () -> Unit, manage: () -> Unit, create: NewChats, edit: (String, Bot) -> Unit,
    hidden: String, setHidden: (String) -> Unit, sectionOrders: MutableMap<String, List<String>>, byComputer: Boolean,
    setByComputer: (Boolean) -> Unit, mergedOrder: List<String>, setMergedOrder: (List<String>) -> Unit) {
    var confirmDelete by remember { mutableStateOf<Pair<String, Bot>?>(null) }
    // A bot whose agent starts over with a fresh context, once confirmed.
    var confirmNewSession by remember { mutableStateOf<Pair<String, Bot>?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    val context = LocalContext.current
    var folded by remember { mutableStateOf(FoldedSections.load(context)) }
    var openHidden by remember { mutableStateOf(OpenHiddenSections.load(context)) }
    val toggleHidden = { scope: String ->
        openHidden = if (scope in openHidden) openHidden - scope else openHidden + scope
        OpenHiddenSections.save(context, openHidden)
        Analytics.capture(AnalyticsEvent.HiddenSectionToggled(open = scope in openHidden))
    }
    // The search field is open, and what it finds bots by. It has the whole screen, and ends with the drawer.
    var searching by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    val endSearch = { searching = false; query = "" }
    LaunchedEffect(searching) { drawer.fill(searching) }
    LaunchedEffect(drawer.isShown) { if (!drawer.isShown) endSearch() }
    if (searching) BackHandler(onBack = endSearch)
    var collapsed by remember { mutableStateOf(RosterComputers.folded(context)) }
    val listState = rememberLazyListState()
    val agentLogos by AppearancePreferences.agentLogos.collectAsStateWithLifecycle()
    val portraitStyle by AppearancePreferences.agentPortrait.collectAsStateWithLifecycle()
    val rosters = remember(app.contextId) { mutableMapOf<String, RosterBlock>() }
    val shownIds = ComputerSelection(states.map { it.computer.id }, hidden).shown
    val shown = states.filter { it.computer.id in shownIds }
    // The list's layout, kept on this device; several computers each get a heading unless the list is asked for as one ([byComputer]).
    var byStatus by remember { mutableStateOf(BotListLayout.byStatus(context)) }
    val several = shown.size > 1
    val grouped = several && byComputer
    // Not grouped, several computers' bots are one list in this device's interleaving (`mergedRoster`); each host keeps its own bots' order.
    val merged = several && !byComputer
    // The computers shown that can move a bot with a new message to the top: theirs to keep, so it reaches every device.
    val ordering = shown.filter { it.connection is LinkState.Ready && autoOrder(it.hello) != null }
    val byActivity = ordering.isNotEmpty() && ordering.all { autoOrder(it.hello) == true }
    // Nothing moves under the finger while the drawer is open but what the user moves.
    val held = remember { HeldRows<ListLine>(ListLine::key) }
    val statuses = remember { HeldStatuses() }
    var loose by remember { mutableStateOf(false) }
    if (!drawer.isShown) loose = false
    val layOut = { option: LayoutOption, on: Boolean ->
        Analytics.capture(AnalyticsEvent.ListLayoutChanged(LayoutList.Bots, option, on))
        when (option) {
            LayoutOption.Computer -> setByComputer(on)
            LayoutOption.Status -> { byStatus = on; BotListLayout.setByStatus(context, on) }
            // The new order shows as soon as the computers have it.
            else -> { loose = true; ordering.forEach { accounts.store(it.computer.id)?.setAutoOrder(on) } }
        }
    }
    val options = listOfNotNull(
        layoutOption("Group by computer", byComputer) { layOut(LayoutOption.Computer, it) },
        layoutOption("Group by status", byStatus) { layOut(LayoutOption.Status, it) },
        layoutOption("Sort by last active", byActivity) { layOut(LayoutOption.Activity, it) }.takeIf { ordering.isNotEmpty() },
    )
    val computerReorder = remember { ListReorder() }
    computerReorder.names = shown.map { it.computer.id }
    computerReorder.save = { ids -> accounts.orderComputers(ids) }
    computerReorder.position = { id -> listState.layoutInfo.visibleItemsInfo.firstOrNull { it.key == "computer:$id" }?.offset?.toFloat() ?: 0f }
    // A lifted heading folds every computer's bots into their headings while it moves.
    val movingComputer = computerReorder.dragged != null
    val ordered = computerReorder.shown.mapNotNull { id -> shown.firstOrNull { it.computer.id == id } }
    statuses.holds = drawer.isShown && !loose && byStatus
    val statusOf = { key: String, bot: Bot -> if (byStatus) rosterStatus(bot)?.let { statuses.group(key, it) } else null }
    for (state in shown) rosters.getOrPut(state.computer.id) { RosterBlock(context, SectionOrders.key(app.contextId, state.computer.id), sectionOrders) }
        .sync(roster(state.bots), state.computer.id, listState, { statusOf(MergedBot(state.computer.id, it).key, it) }) { ids, refused -> accounts.store(state.computer.id)?.reorder(ids, refused) }
    val owners = ordered.mapNotNull { state -> accounts.store(state.computer.id)?.let { store ->
        state.computer.id to Owner(state, store, logos = agentLogos && state.hello != null && roster(state.bots).mixesAgents(), several, portraitStyle)
    } }.toMap()
    val owned = ordered.filter { it.computer.id in owners }
    val mergedList = if (merged) MergedList(owned, mergedOrder) else null
    val mergedBlock = mergedList?.let { list ->
        rosters.getOrPut(MERGED) { RosterBlock(context, SectionOrders.key(app.contextId, MERGED), sectionOrders) }.also { block ->
            // A drop keeps the interleaving here and tells each computer whose own order changed.
            block.sync(list.bots, MERGED, listState, { statusOf(list.owner(it)?.key ?: it.id, it) }, { bot -> list.owner(bot)?.key ?: bot.id }) { keys, refused ->
                val byKey = list.items.associateBy(MergedBot::key)
                val items = keys.mapNotNull(byKey::get)
                // The merged-list bug: a drop that springs back (stays at 0 since its fix).
                if (!holds(items)) Analytics.capture(AnalyticsEvent.BotDragRefused(grouped = false))
                setMergedOrder(savedOrder(mergedOrder, items.map(MergedBot::key)))
                val current = { id: String -> shown.firstOrNull { it.computer.id == id }?.let { roster(it.bots).map(Bot::id) }.orEmpty() }
                for ((id, ids) in computerOrders(items, current)) accounts.store(id)?.reorder(ids, refused)
            }
        }
    }
    // A folded section renamed or removed here (merged: on every computer that has it) stays folded under its new name, at
    // once, like its bots; a refusal puts the folds back, reading and writing the stored ones, as the list may have left the screen.
    val renameSection = { roster: RosterBlock, stores: List<AppStore>, from: String, to: String? ->
        // It keeps its place in the merged list's order and in each renamed computer's, whichever shows.
        val saveOrder = { key: String, order: List<String> -> sectionOrders[key] = order; SectionOrders.save(context, key, order) }
        val others = (listOf(MERGED) + stores.map(AppStore::id)).map { SectionOrders.key(app.contextId, it) }.distinct() - roster.key
        val othersBefore = others.associateWith { sectionOrders[it] ?: SectionOrders.load(context, it) }
        val othersAfter = othersBefore.mapValues { (_, order) -> renamedSectionOrder(order, from, to) }
        othersAfter.forEach(saveOrder)
        val orderBefore = roster.order
        val orderAfter = renamedSectionOrder(roster.sections.names, from, to)
        roster.sections.save(orderAfter)
        val before = folded
        val renamed = foldsAfterRename(before, from, to)
        folded = renamed
        FoldedSections.save(context, renamed)
        for (store in stores) store.renameSection(from, to) {
            if (SectionOrders.load(context, roster.key) == orderAfter) roster.sections.save(orderBefore)
            othersAfter.forEach { (key, order) -> if (SectionOrders.load(context, key) == order) saveOrder(key, othersBefore.getValue(key)) }
            folded = foldsAfterRefusal(FoldedSections.load(context), renamed, before).also { FoldedSections.save(context, it) }
        }
    }
    val toggleSection = { name: String -> folded = if (name in folded) folded - name else folded + name; FoldedSections.save(context, folded) }
    val leave = { open: () -> Unit -> drawer.close(DrawerEnd.Row); open() }
    val rosterActions = { roster: RosterBlock, stores: (String) -> List<AppStore> -> RosterActions({ id, bot -> leave { accounts.store(id)?.openBot(bot.id) } }, toggleSection,
        rename = { name -> naming = Naming("Rename section", name) { renameSection(roster, stores(name), name, it) } },
        remove = { name -> renameSection(roster, stores(name), name, null) },
        newSection = { id, bot -> naming = Naming("New section", "") { accounts.store(id)?.setSection(bot.id, it) } },
        edit = edit, newSession = { id, bot -> confirmNewSession = id to bot }, delete = { id, bot -> confirmDelete = id to bot })
    }
    val scopes = (if (mergedList != null && mergedBlock != null) listOf(RosterScope(mergedBlock.shown(MERGED, hiddenItems(owned), mergedList::owner), mergedBlock,
        menuSections(ordered.flatMap { it.bots }), ordered.any { it.supportsSections },
        rosterActions(mergedBlock) { name -> ordered.filter { s -> s.bots.any { it.section == name } }.mapNotNull { accounts.store(it.computer.id) } }))
    else owned.map { state ->
        val id = state.computer.id
        val roster = rosters.getValue(id)
        RosterScope(roster.shown(id, hiddenItems(listOf(state))) { MergedBot(id, it) }, roster, menuSections(state.bots), state.supportsSections,
            rosterActions(roster) { listOfNotNull(accounts.store(id)) })
    }).associateBy { it.block.scope }
    val workflows by remember(owned) { derivedStateOf {
        owned.flatMap { state -> pinnedWorkflows(context, state).map { ListLine.Workflow(state.computer.id, it) } }
    } }
    val search = query.trim()
    val blocks = scopes.values.map { it.block }
    val now = when {
        search.isNotEmpty() -> foundLines(blocks, search)
        // Nothing but the headings while one of them moves.
        movingComputer -> listLines(emptyList(), blocks, grouped).filterIsInstance<ListLine.Heading>()
        else -> listLines(workflows, blocks, grouped, collapsed, folded, openHidden, byStatus)
    }
    val lines = if (drawer.isShown && !loose) {
        held.inPlace(now, listOf(search, movingComputer, grouped, collapsed, folded, openHidden, byStatus, rowsThere(now), blocks.map(ListBlock::arrangement),
            scopes.values.map { it.roster.reorder.moves }))
    } else now.also { held.release() }
    val rows = lines.filterIsInstance<ListLine.Row>().groupBy(ListLine.Row::scope)
    for ((name, scope) in scopes) scope.roster.reorder.let { reorder -> reorder.held = rows[name].orEmpty().map { reorder.key(it.item.bot) } }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
        ScrollEdge(Edge.Top, top + 64.dp)
        // The title over how its computers are connected; the desktop list header's buttons: the computers to show, Search and New.
        val summary = connectionSummary(shown)
        BoxWithConstraints(Modifier.statusBarsPadding()) {
            // On a narrow phone the buttons stand closer, for the title's sake.
            val between = if (maxWidth < Drawer.WIDTH) Space.s4 else Space.s8
            ListHeader({ AccountSwitcherButton(app, account, tight = maxWidth < Drawer.TIGHT) }, tr("Bots"),
                TitleLine.Words(summary.filled(tr(summary.template))), searching, query, { query = it }, endSearch,
                prompt = "Search bots", between = between, end = Space.s8) {
                ComputerFilterHeader(states, hidden, setHidden, { for (state in shown) accounts.store(state.computer.id)?.reconnect() }, manage, options)
                HeaderButton("magnifyingglass", "Search") { searching = true }
                NewMenuButton(create)
            }
        }
    }) {
        // Pull to refresh reconnects every computer and asks the account for its computers again (iOS `refreshable`).
        PullToRefresh({ accounts.refreshRoster() }, Modifier.fillMaxSize(), indicatorTop = top + GLASS_HEADER_HEIGHT) {
        LazyColumn(Modifier.fillMaxSize(), state = listState, contentPadding = PaddingValues(start = Space.s8, end = Space.s8, top = top + GLASS_HEADER_HEIGHT + Space.s6, bottom = bottom + Space.s24)) {
            // A newer app release (dismissible; everything still works). Computers update themselves, so a newer host gets no reminder here.
            item("appUpdate") { AppUpdateReminder(Modifier.padding(horizontal = Space.s8, vertical = Space.s4)) }
            // One computer: its update notice leads the list. A computer waiting for an update has its card instead; its bots may not be readable yet.
            if (!grouped) for (state in shown) state.mismatch?.let { mismatch -> item("update:${state.computer.id}") {
                accounts.store(state.computer.id)?.let { store -> UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(Space.s8)) }
            } }
            // Only hidden bots: the Hidden section is the list.
            if (shown.all { roster(it.bots).isEmpty() && it.mismatch == null && hiddenBots(it.bots).isEmpty() }) item("empty") {
                // Only a shown computer's are waited for.
                val waits = shown.any(AppState::awaitsBots)
                if (!waits) LaunchedEffect(shownIds) { for (id in shownIds) accounts.store(id)?.listedEmpty() }
                // Computers that turned this phone away count as none: the way on is in Computers.
                EmptyRoster(create.bot, waits, hasComputer = states.any { !app.isStale(it, states) }, showComputers = manage)
            }
            items(lines, key = ListLine::key) { line ->
                when (line) {
                    ListLine.Pinned -> RosterLabel("Pinned", Modifier.animateItem())
                    is ListLine.Workflow -> Box(Modifier.animateItem().contextActions(onClick = { leave { accounts.focusWorkflows(line.computer, line.workflow.id) } }) {
                        listOf(MenuItem("Unpin", icon = "pin.slash") { WorkflowPins.toggle(context, line.computer, line.workflow.id) })
                    }) { PinnedWorkflowRow(line.workflow, owners.getValue(line.computer).state) }
                    is ListLine.Heading -> ComputerHeading(owners.getValue(line.computer), computerReorder, line.dot,
                        folded = movingComputer || line.computer in collapsed, stale = app.isStale(owners.getValue(line.computer).state, states)) {
                        collapsed = if (line.computer in collapsed) collapsed - line.computer else collapsed + line.computer
                        RosterComputers.setFolded(context, collapsed)
                    }
                    is ListLine.Section -> SectionLine(line.line, scopes.getValue(line.scope))
                    is ListLine.Row -> BotLine(line.item.bot, owners.getValue(line.item.computerId), scopes.getValue(line.scope), moves = search.isEmpty(),
                        chosen = line.item.isIn(chosen))
                    is ListLine.Hidden -> SectionHeader(RosterLine.Header(tr("Hidden"), line.count, null, folded = !line.open), { toggleHidden(line.scope) },
                        emptyList(), Modifier.animateItem())
                    is ListLine.HiddenRow -> Box(Modifier.animateItem()) {
                        HiddenBotRowItem(line.item.bot, owners.getValue(line.item.computerId), scopes.getValue(line.scope).actions, line.item.isIn(chosen))
                    }
                }
            }
        }
        }
    }
    val target = lastOf(confirmDelete)
    val deleting = target?.second
    ConfirmationDialog(fill(tr("Delete {name}?"), "name" to deleting?.name.orEmpty()), confirmDelete != null, { confirmDelete = null },
        message = deleting?.let { deleteMessage(it, translator()) }) {
        // lastOf keeps the target through the fade-out and the press (dismiss clears confirmDelete first).
        listOfNotNull(target?.let { (id, bot) ->
            DialogAction(if (bot.kind == "group") "Delete group chat" else "Delete bot and its conversation", destructive = true) {
                accounts.store(id)?.deleteBot(bot) {}
            }
        })
    }
    ConfirmationDialog("Start a new session?", confirmNewSession != null, { confirmNewSession = null },
        message = "The conversation stays here, but the agent starts with a fresh context.") {
        // Taken now: the dialog dismisses (clearing it) before it runs the action.
        listOfNotNull(confirmNewSession?.let { (id, bot) -> DialogAction("New session") { accounts.store(id)?.newSession(bot) } })
    }
    NameDialog(naming, "Section name", { naming = null }, ::limitSectionName, ::sectionName)
}

/** A computer's heading (and, while it needs one, its update notice) that drags to reorder the computers; [dot]: the bots' under it. */
@Composable private fun LazyItemScope.ComputerHeading(owner: Owner, reorder: ListReorder, dot: NotificationDot?, folded: Boolean, stale: Boolean,
    toggle: () -> Unit) {
    val state = owner.state
    val id = state.computer.id
    // Not synced while it needs an update or still sends them: "No bots yet" wouldn't be true; nor over its Hidden section.
    val empty = state.mismatch == null && !state.awaitsBots && showsNoBots(state.bots)
    LaunchedEffect(empty && !folded) { if (empty && !folded) owner.store.listedEmpty() }
    Column(reorderable(reorder, id)) {
        ComputerSection(state, empty, folded = folded, stale = stale,
            toggle = { headingTapped(ComputerHeadingTarget.Fold, toggle) }, move = { reorder.move(id, it) }, drag = reorder.handle(id), dot = dot,
            reconnect = { headingTapped(ComputerHeadingTarget.Reconnect) { owner.store.reconnect() } }.takeIf { state.canReconnect })
        state.mismatch?.let { UpdateNeededCard(state, it, owner.store::requestHostUpdate, Modifier.padding(Space.s8)) }
    }
}

/** Reports which of a computer's heading's spots took a tap or accessibility action (`computer_heading_tapped`), then does it. */
private fun headingTapped(target: ComputerHeadingTarget, action: () -> Unit) {
    Analytics.capture(AnalyticsEvent.ComputerHeadingTapped(target))
    action()
}

/**
 * A bot's computer as its row shows it. [logos]: the agent's logo marks each avatar only while the computer's bots mix
 * agents; not before hello: it names the logos, and without it every badge would be the same generic one. [named]: the list
 * shows several computers' bots, so a row says which is its own. [portrait]: the agent's picture alone, or the chosen icon
 * with its logo in the corner.
 */
private class Owner(val state: AppState, val store: AppStore, val logos: Boolean, val named: Boolean, val portrait: AgentPortrait)

/** What a block's rows (by their computer's id) and section headings ask of the roster. */
private class RosterActions(val open: (String, Bot) -> Unit, val toggleSection: (String) -> Unit, val rename: (String) -> Unit, val remove: (String) -> Unit,
    val newSection: (String, Bot) -> Unit, val edit: (String, Bot) -> Unit, val newSession: (String, Bot) -> Unit, val delete: (String, Bot) -> Unit)

/** One [block] of the list with its drags ([roster]) and what its menus offer: the [sections] a bot can move to, and [actions]. */
private class RosterScope(val block: ListBlock, val roster: RosterBlock, val sections: List<String>, val supportsSections: Boolean, val actions: RosterActions)

/** The hidden bots of [states], by name. */
private fun hiddenItems(states: List<AppState>): List<MergedBot> = hiddenRoster(states) { it.bots }.map { (state, bot) -> MergedBot(state.computer.id, bot) }

/** [chat] is its own. */
internal fun MergedBot.isIn(chat: ShownChat?): Boolean = ShownChat(computerId, bot.id).sameBot(chat)

/** A section's heading, the "Bots" label or a status group's, in [scope]. */
@Composable private fun LazyItemScope.SectionLine(line: RosterLine, scope: RosterScope) {
    val sections = scope.roster.sections
    val actions = scope.actions
    when (line) {
        // Folding drops the section's rows from the list; animateItem fades them out and slides the rest up.
        is RosterLine.Header -> SectionHeader(line, toggle = { actions.toggleSection(line.name) },
            actions = if (scope.supportsSections) sectionActions(rename = { actions.rename(line.name) }, remove = { actions.remove(line.name) }) else emptyList(),
            modifier = reorderable(sections, line.name),
            drag = sections.handle(line.name),
            move = { sections.move(line.name, it) })
        RosterLine.Label -> RosterLabel("Bots", reorderable(sections, ""), sections.handle("")) { sections.move("", it) }
        is RosterLine.Status -> StatusLabel(line.group.title(bots = true), line.count, Modifier.animateItem())
        // A bot has a line of its own (`ListLine.Row`).
        is RosterLine.Row -> Unit
    }
}

/** A bot's row, which [moves] among those of its [scope]; a search shows only some of them. */
@Composable private fun LazyItemScope.BotLine(bot: Bot, owner: Owner, scope: RosterScope, moves: Boolean, chosen: Boolean) {
    val reorder = scope.roster.reorder
    val key = reorder.key(bot)
    Box(Modifier.onSizeChanged { reorder.heights[key] = it.height }
        .then(if (reorder.dragged == key) Modifier.zIndex(1f).graphicsLayer { translationY = reorder.offset; scaleX = 1.02f; scaleY = 1.02f }
            else Modifier.animateItem())) {
        BotRowItem(bot, owner, reorder.handle(key).takeIf { moves }, { reorder.step(key, it) }, scope.sections, scope.actions, chosen)
    }
}

/** A hidden bot's row: dimmed, opens its chat like any; touch and hold shows it in the list again (iOS `hiddenRow`). Never the lead,
 *  which can't be hidden, so Delete is always offered. */
@Composable private fun HiddenBotRowItem(bot: Bot, owner: Owner, actions: RosterActions, chosen: Boolean) {
    val state = owner.state
    val store = owner.store
    val id = state.computer.id
    val label = spokenName(bot, owner)
    val face = rosterFace(bot, state, logos = false, owner.portrait)
    Box(Modifier.fillMaxWidth().contextActions(onClick = { actions.open(id, bot) }, preview = { BotRow(bot, state, face) }) {
        listOf(
            MenuItem("Unhide", icon = "eye") {
                Analytics.capture(AnalyticsEvent.BotUnhiddenFromList)
                store.command("updateBot", buildJsonObject { put("id", bot.id); put("hidden", false) }, "roster:" + bot.id)
            },
        ) + sharedItems(bot, id, store, actions) + MenuItem("Delete", icon = "trash", destructive = true) { actions.delete(id, bot) }
    }.semantics { contentDescription = label; if (chosen) selected = true }.graphicsLayer { alpha = 0.5f }) {
        BotRow(bot, state, face, chosen)
    }
}

/** Edit profile (Edit group), Mark as read and New session: in every row's menu, hidden or not (iOS `sharedItems`). */
private fun sharedItems(bot: Bot, id: String, store: AppStore, actions: RosterActions): List<MenuItem> = listOfNotNull(
    if (bot.kind == "group") MenuItem(if (bot.ownedBy == null) "Edit group" else "Group chat", icon = "person.2") { actions.edit(id, bot) }
    else MenuItem("Edit profile", icon = "pencil") { actions.edit(id, bot) },
    MenuItem("Mark as read", icon = "checkmark.message") {
        store.command("markRead", buildJsonObject { put("botId", bot.id) }, "roster:" + bot.id)
    },
    // A group has no agent session of its own.
    MenuItem("New session", icon = "arrow.counterclockwise") { actions.newSession(id, bot) }.takeIf { bot.kind != "group" },
)

/**
 * Drag-to-reorder for the roster (iOS `List.onMove`): long-press a row, then move it, or TalkBack's steps. A move starts from the
 * order the list shows, and what it makes of it shows until the host's synced order catches up, or the host doesn't take it.
 */
internal class RosterReorder {
    var roster: List<Bot> = emptyList()
    /** What tells [roster]'s bots apart: the id, or in the merged list `MergedBot.key`. */
    var key: (Bot) -> String = Bot::id
    /** With Group by status on, the status group a bot moves within ([rosterStatus]); none otherwise. */
    var group: (Bot) -> StatusGroup? = { null }
    /** [roster]'s bots as the list shows them: while it is open its rows keep their places ([HeldRows]). */
    var held: List<String> = emptyList()
    /** Saves an order the user made; the second runs when that failed. */
    var save: (List<String>, refused: () -> Unit) -> Unit = { _, _ -> }
    var order by mutableStateOf<List<String>?>(null)
    /** Counts the places the user moved a bot, and those it went back from: each shows at once in a list that keeps its rows. */
    var moves by mutableIntStateOf(0)
        private set
    var dragged by mutableStateOf<String?>(null)
    var offset by mutableFloatStateOf(0f)
    val heights = mutableMapOf<String, Int>()
    private val handles = mutableMapOf<String, ContextDrag>()
    private val synced: List<String> get() = roster.map(key)
    private val standing: List<String> get() = order ?: heldOrder(roster, held, key, group)

    fun shown(bots: List<Bot>): List<Bot> {
        val ids = order ?: return bots
        // Dropped and synced: the host's order is the one to show again.
        if (dragged == null && ids == synced) { order = null; return bots }
        return bots.inOrder(ids)
    }

    private fun List<Bot>.inOrder(ids: List<String>) = ids.mapNotNull { id -> firstOrNull { key(it) == id } } + filter { key(it) !in ids }

    /** One place up (-1) or down (+1), TalkBack's way to reorder; false when there's no place to go. */
    fun step(id: String, offset: Int): Boolean {
        val stepped = moved(roster.inOrder(standing), id, offset, key, group) ?: return false
        order = stepped
        moves++
        keep(stepped)
        return true
    }

    /** A later move keeps its own order on screen until its own answer. */
    private fun keep(moved: List<String>) = save(moved) { if (dragged == null && order == moved) { order = null; moves++ } }

    fun handle(id: String): ContextDrag = handles.getOrPut(id) {
        var before: List<String>? = null
        var lifted = emptyList<String>()
        ContextDrag(start = { before = order; lifted = standing; order = lifted; dragged = id; offset = 0f }, move = { step -> offset += step; swap(id) }, end = {
            val dropped = order
            dragged = null; offset = 0f
            if (dropped != null && dropped != lifted) keep(dropped) else order = before
        })
    }

    /** Past half its height, the row takes the place of the next bot it may pass ([moved]): headers and other sections stay put. */
    private fun swap(id: String) {
        val bots = shown(roster)
        val direction = if (offset > 0) 1 else -1
        val swapped = moved(bots, id, direction, key, group) ?: return
        val height = heights[swapped[bots.indexOfFirst { key(it) == id }]] ?: return
        if (kotlin.math.abs(offset) < height / 2f) return
        order = swapped
        moves++
        offset -= direction * height
    }
}

/** Roster order: pinned bots, then where the user dragged them, then most recent activity. */
internal fun roster(bots: List<Bot>): List<Bot> = bots.filter { !it.deleted && !it.hidden && it.conversation == null }
    .sortedWith(compareBy<Bot> { it.band }.thenBy { it.position }.thenByDescending { it.lastAt })

/**
 * The roster order with a bot swapped with the next bot up (-1) or down (+1) that shows beside it, or null when there's none:
 * a bot stays in its band (`Bot.band`: pinned bots, the rest); pinned bots move among all the pinned, the others
 * among bots of their section (or of none) and of their [group] (Group by status's), skipping the bots between. Swapping
 * in the user's order, a grouped drag keeps the groups out of the order saved (desktop `keepPlaces`).
 */
internal fun moved(roster: List<Bot>, id: String, offset: Int, key: (Bot) -> String = Bot::id, group: (Bot) -> StatusGroup? = { null }): List<String>? {
    val at = roster.indexOfFirst { key(it) == id }
    if (at < 0) return null
    val next = generateSequence(at + offset) { it + offset }.takeWhile { it in roster.indices }
        .firstOrNull { roster[it].lane(group) == roster[at].lane(group) } ?: return null
    return roster.map(key).toMutableList().apply { this[at] = key(roster[next]); this[next] = id }
}

/** The bots that move among each other have the same one: pinned bots all do, the others by their section and their [group]. */
private fun Bot.lane(group: (Bot) -> StatusGroup?) = Triple(band, section.takeUnless { pinned }, group(this))

/**
 * [roster] with the bots that move among each other ([moved]) in the order they are [held] in on the screen, one the list doesn't show yet
 * after them; which places are theirs stays the user's own.
 */
internal fun heldOrder(roster: List<Bot>, held: List<String>, key: (Bot) -> String = Bot::id, group: (Bot) -> StatusGroup? = { null }): List<String> {
    val places = held.withIndex().associate { (place, id) -> id to place }
    val waiting = roster.groupBy { it.lane(group) }.mapValues { (_, bots) -> bots.map(key).sortedBy { places[it] ?: Int.MAX_VALUE }.iterator() }
    return roster.map { waiting.getValue(it.lane(group)).next() }
}

@Composable private fun BotRowItem(bot: Bot, owner: Owner, drag: ContextDrag?, step: (Int) -> Boolean, sections: List<String>, actions: RosterActions, chosen: Boolean) {
    val state = owner.state
    val store = owner.store
    val id = state.computer.id
    val label = spokenName(bot, owner)
    val face = rosterFace(bot, state, owner.logos, owner.portrait)
    val translate = translator()
    Box(Modifier.fillMaxWidth().contextActions(onClick = { actions.open(id, bot) }, reorder = drag, preview = { BotRow(bot, state, face) }) {
        listOfNotNull(
            MenuItem(if (bot.pinned) "Unpin" else "Pin", icon = if (bot.pinned) "pin.slash" else "pin") {
                store.command("updateBot", buildJsonObject { put("id", bot.id); put("pinned", !bot.pinned) }, "roster:" + bot.id)
            },
            if (state.supportsSections) sectionMenu(bot, sections, { store.setSection(bot.id, it) }, { actions.newSection(id, bot) }) else null,
        ) + sharedItems(bot, id, store, actions) + listOfNotNull(
            MenuItem("Make lead agent", icon = "star") {
                store.command("setLead", buildJsonObject { put("botId", bot.id) }, "roster:" + bot.id)
            }.takeIf { !bot.lead && bot.kind != "group" && state.supportsLeadChoice },
            MenuItem("Remove as lead agent", icon = "star.slash", detail = "Its routines, like Check in, keep running") {
                store.command("removeLead", buildJsonObject { put("botId", bot.id) }, "roster:" + bot.id)
            }.takeIf { bot.lead && state.supportsLeadRemoval },
            // The lead stays in the list.
            MenuItem("Hide from list", icon = "eye.slash") {
                store.command("updateBot", buildJsonObject { put("id", bot.id); put("hidden", true) }, "roster:" + bot.id)
            }.takeUnless { bot.lead },
            // An older computer keeps its lead.
            MenuItem("Delete", icon = "trash", destructive = true) { actions.delete(id, bot) }.takeIf { !bot.lead || state.supportsLeadChoice },
        )
    }.semantics {
        contentDescription = label
        if (chosen) selected = true
        // TalkBack's way to reorder (the drag needs a touch and hold, then a move).
        if (drag != null) customActions = listOf(-1 to "Move up", 1 to "Move down").map { (offset, title) ->
            CustomAccessibilityAction(translate(title)) { step(offset) }
        }
    }) {
        BotRow(bot, state, face, chosen)
    }
}

/** What TalkBack calls a roster row: its bot, and with several computers which one it's on. */
@Composable private fun spokenName(bot: Bot, owner: Owner): String =
    if (owner.named) fill(tr("{bot} on {computer}"), "bot" to bot.name, "computer" to owner.state.hostName) else bot.name

/** A roster row's avatar face: with Original picture the agent's picture on every row (a hidden one included; a group's,
 *  its members' agents); otherwise the character, with its agent's logo in the corner while [logos]. */
@Composable private fun rosterFace(bot: Bot, state: AppState, logos: Boolean, style: AgentPortrait): RosterFace {
    val original = style == AgentPortrait.Original
    if (bot.kind == "group") {
        return if (original) RosterFace.GroupPictures(bot.memberBots(state.bots).map { agentRegistry(state, it.runningAgent) }) else RosterFace.Character
    }
    val mark = AgentMark(agentRegistry(state, bot.runningAgent), backendName(state, bot.runningAgent))
    return when {
        original -> RosterFace.Picture(mark)
        logos -> RosterFace.Badge(mark)
        else -> RosterFace.Character
    }
}

/** The bot's newest message as the list shows it: the user's own says so in the app's language. */
internal fun Bot.lastLine(translate: (String) -> String): String? {
    val mine = lastMessage?.takeIf { lastMine && it.startsWith("You: ") } ?: return lastMessage
    return fill(translate("You: {text}"), "text" to mine.removePrefix("You: "))
}

/** The first non-empty line, without Markdown markers (CodyncKit `MessagePreview`). */
internal fun messagePreview(text: String): String {
    val first = text.lines().map(String::trim).firstOrNull(String::isNotEmpty).orEmpty()
    return first.dropWhile { it in "#>-* " }.replace("**", "").replace("`", "")
}

/**
 * What stands where the bots would, before there is one: how to make the first, or how to reach a computer that can (iOS `EmptyRoster`).
 * While it [waits] for some that are still on their way, nobody knows that there is none.
 */
@Composable internal fun EmptyRoster(create: (() -> Unit)?, waits: Boolean, hasComputer: Boolean, showComputers: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s8, vertical = Space.s40), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s14)) {
        if (waits) Spinner(28.dp)
        else {
            CharacterAvatar("cloud", "green", 72.dp)
            Text(tr("No bots yet"), style = Type.title3.semibold, color = Palette.text)
            Text(tr(if (hasComputer) "Create a bot for each kind of work — a reviewer, a fixer, a docs writer — and point it at a project."
                else "Ask one of your account's computers for access, or pair one with its code."),
                style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
            if (create != null) PrimaryButton("Create your first bot", action = create)
            else if (!hasComputer) PrimaryButton("Computers", action = showComputers)
        }
    }
}

/** The account capsule: who's signed in, opening the Account sheet; in a [tight] bar without its arrow. */
@Composable internal fun AccountSwitcherButton(state: AccountContext, open: () -> Unit, tight: Boolean = false) {
    val (source, pressed) = rememberPress()
    val account = state.account.current?.title ?: tr("Local pairing")
    val label = tr("Account")
    Row(Modifier.height(44.dp).glass(Capsule(), pressed = pressed)
        .clickable(source, null, role = Role.Button, onClick = open)
        .semantics { contentDescription = label; stateDescription = account }
        .padding(start = Space.s8, end = if (tight) Space.s8 else Space.s12),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        AccountAvatar(state, 30.dp)
        if (!tight) Symbol("chevron.down", size = 21.dp, tint = Palette.secondary)
    }
}

@Composable private fun NewMenuButton(create: NewChats) {
    DropdownMenu({
        listOf(MenuItem("New bot", icon = "plus", enabled = create.bot != null) { create.bot?.invoke() },
            MenuItem("New group chat", icon = "person.2", enabled = create.group != null) { create.group?.invoke() })
    }, Modifier.size(44.dp).glass(Capsule()), enabled = create.bot != null, label = "New") {
        Symbol("plus", Modifier.graphicsLayer { alpha = if (create.bot != null) 1f else 0.35f }, size = 30.dp, tint = Palette.text)
    }
}

/** An agent's name: the one the computer gives it, else its product's. */
@Composable internal fun backendName(state: AppState, id: String): String = backendNamer(state)(id)

/** [backendName] as a function, for code outside composition. */
@Composable internal fun backendNamer(state: AppState): (String) -> String {
    val custom = tr("Custom agent")
    return { id ->
        state.hello?.get("backends")?.let { it as? kotlinx.serialization.json.JsonArray }
            ?.firstOrNull { (it as? kotlinx.serialization.json.JsonObject)?.get("id") == JsonPrimitive(id) }
            ?.let { ((it as kotlinx.serialization.json.JsonObject)["name"] as? JsonPrimitive)?.content }
            ?: when (id) { "claude" -> "Claude Code"; "codex" -> "Codex"; "opencode" -> "OpenCode"; "grok" -> "Grok Build"; "gemini" -> "Gemini CLI"; else -> custom }
    }
}
