package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import android.content.Context
import androidx.compose.ui.unit.Dp
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.zIndex
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coil3.compose.AsyncImage
import com.codync.android.core.Bot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.LinkState
import com.codync.android.core.MERGED
import com.codync.android.core.MergedBot
import com.codync.android.core.StatusGroup
import com.codync.android.core.computerOrders
import com.codync.android.core.fill
import com.codync.android.core.folderName
import com.codync.android.core.highestDot
import com.codync.android.core.holds
import com.codync.android.core.mixesAgents
import com.codync.android.core.runningAgent
import com.codync.android.core.savedOrder
import com.codync.android.core.memberCount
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

    /** Points the drags at [bots] (in their saved order; [rowKey] tells them apart; [byStatus]: within their status group) and their
     *  sections as [list] shows them under [prefix]. */
    fun sync(bots: List<Bot>, prefix: String, list: LazyListState, byStatus: Boolean, rowKey: (Bot) -> String = Bot::id, save: (List<String>) -> Unit) {
        reorder.roster = bots
        reorder.key = rowKey
        reorder.group = if (byStatus) ::rosterStatus else { _ -> null }
        reorder.save = save
        sections.names = orderedSections(sectionNames(bots.filterNot { it.pinned }) +
            if (bots.any { !it.pinned && it.section == null }) listOf("") else emptyList(), order)
        sections.save = { order = it; sections.names = it; SectionOrders.save(context, key, it) }
        sections.position = { name ->
            val item = "$prefix:" + if (name.isEmpty()) "label:bots" else "section:$name"
            list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == item }?.offset?.toFloat() ?: 0f
        }
    }
}

/**
 * The roster, as iOS `BotListView` draws it: every bot on every computer is a person you can message. One
 * computer shows a flat list; more get a heading each, which folds its bots and drags to reorder the computers.
 */
@Composable internal fun BotListView(app: AccountContext, states: List<AppState>, accounts: AccountStore, account: () -> Unit, manage: () -> Unit,
    newBot: (String) -> Unit, newGroup: (String) -> Unit, edit: (String, Bot) -> Unit, marketplace: (String) -> Unit, bottomInset: Dp,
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
    var pins by remember { mutableStateOf(0) }
    // The search field is open, and what it finds bots by.
    // Saveable: kept while a page pushed over the list is open, so Back returns to the search, as on iOS.
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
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
    val layOut = { option: LayoutOption, on: Boolean ->
        Analytics.capture(AnalyticsEvent.ListLayoutChanged(LayoutList.Bots, option, on))
        when (option) {
            LayoutOption.Computer -> setByComputer(on)
            LayoutOption.Status -> { byStatus = on; BotListLayout.setByStatus(context, on) }
            else -> ordering.forEach { accounts.store(it.computer.id)?.setAutoOrder(on) }
        }
    }
    val options = listOfNotNull(
        layoutOption("Group by computer", byComputer) { layOut(LayoutOption.Computer, it) },
        layoutOption("Group by status", byStatus) { layOut(LayoutOption.Status, it) },
        layoutOption("Sort by last active", byActivity) { layOut(LayoutOption.Activity, it) }.takeIf { ordering.isNotEmpty() },
    )
    // Computers that can take a new bot once they're connected, and the ones that can right now (iOS `availableStores`, `onlineStores`).
    val available = availableComputers(app, states)
    val online = available.filter { it.actualConnection is LinkState.Ready }
    val computerReorder = remember { ListReorder() }
    computerReorder.names = shown.map { it.computer.id }
    computerReorder.save = { ids -> accounts.orderComputers(ids) }
    computerReorder.position = { id -> listState.layoutInfo.visibleItemsInfo.firstOrNull { it.key == "computer:$id" }?.offset?.toFloat() ?: 0f }
    // A lifted heading folds every computer's bots into their headings while it moves.
    val movingComputer = computerReorder.dragged != null
    val ordered = computerReorder.shown.mapNotNull { id -> shown.firstOrNull { it.computer.id == id } }
    for (state in shown) rosters.getOrPut(state.computer.id) { RosterBlock(context, SectionOrders.key(app.contextId, state.computer.id), sectionOrders) }
        .sync(roster(state.bots), state.computer.id, listState, byStatus) { accounts.store(state.computer.id)?.reorder(it) }
    val owners = ordered.mapNotNull { state -> accounts.store(state.computer.id)?.let { store ->
        state.computer.id to Owner(state, store, logos = agentLogos && state.hello != null && roster(state.bots).mixesAgents())
    } }.toMap()
    val mergedList = if (merged) MergedList(ordered.filter { it.computer.id in owners }, mergedOrder) else null
    val mergedBlock = mergedList?.let { list ->
        rosters.getOrPut(MERGED) { RosterBlock(context, SectionOrders.key(app.contextId, MERGED), sectionOrders) }.also { block ->
            // A drop keeps the interleaving here and tells each computer whose own order changed.
            block.sync(list.bots, MERGED, listState, byStatus, { bot -> list.owner(bot)?.key ?: bot.id }) { keys ->
                val byKey = list.items.associateBy(MergedBot::key)
                val items = keys.mapNotNull(byKey::get)
                // The merged-list bug: a drop that springs back (stays at 0 since its fix).
                if (!holds(items)) Analytics.capture(AnalyticsEvent.BotDragRefused(grouped = false))
                setMergedOrder(savedOrder(mergedOrder, items.map(MergedBot::key)))
                val current = { id: String -> shown.firstOrNull { it.computer.id == id }?.let { roster(it.bots).map(Bot::id) }.orEmpty() }
                for ((id, ids) in computerOrders(items, current)) accounts.store(id)?.reorder(ids)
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
    val rosterActions = { roster: RosterBlock, stores: (String) -> List<AppStore> -> RosterActions(toggleSection,
        rename = { name -> naming = Naming("Rename section", name) { renameSection(roster, stores(name), name, it) } },
        remove = { name -> renameSection(roster, stores(name), name, null) },
        newSection = { id, bot -> naming = Naming("New section", "") { accounts.store(id)?.setSection(bot.id, it) } },
        edit = edit, newSession = { id, bot -> confirmNewSession = id to bot }, delete = { id, bot -> confirmDelete = id to bot })
    }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    GlassStage(Modifier.fillMaxSize().background(Palette.background), chrome = {
        ScrollEdge(Edge.Top, top + 64.dp)
        // The title over how its computers are connected; the desktop list header's buttons: the computers to show, Search and New.
        val summary = connectionSummary(shown)
        ListHeader({ AccountSwitcherButton(app, account) }, tr("Bots"), TitleLine.Words(summary.filled(tr(summary.template))), searching, query, { query = it }, { searching = false; query = "" },
            Modifier.statusBarsPadding(), prompt = "Search bots") {
            ComputerFilterHeader(states, hidden, setHidden, { for (state in shown) accounts.store(state.computer.id)?.reconnect() }, manage, options)
            HeaderButton("magnifyingglass", "Search") { searching = true }
            // A new bot starts on the first computer online (its dialog can move it); a group chat gathers one computer's bots.
            NewMenuButton(enabled = available.isNotEmpty(), groupEnabled = online.isNotEmpty(),
                { (online.firstOrNull() ?: available.firstOrNull())?.let { newBot(it.computer.id) } },
                { online.firstOrNull()?.let { newGroup(it.computer.id) } })
        }
    }) {
        // Pull to refresh reconnects every computer and asks the account for its computers again (iOS `refreshable`).
        PullToRefresh({ accounts.refreshRoster() }, Modifier.fillMaxSize(), indicatorTop = top + GLASS_HEADER_HEIGHT) {
        LazyColumn(Modifier.fillMaxSize(), state = listState, contentPadding = PaddingValues(start = Space.s16, end = Space.s16, top = top + GLASS_HEADER_HEIGHT + Space.s6, bottom = bottomInset)) {
            // A newer app release (dismissible; everything still works). Computers update themselves, so a newer host gets no reminder here.
            item("appUpdate") { AppUpdateReminder(Modifier.padding(vertical = Space.s4)) }
            // One computer: its update notice leads the list. A computer waiting for an update has its card instead; its bots may not be readable yet.
            if (!grouped) for (state in shown) state.mismatch?.let { mismatch -> item("update:${state.computer.id}") {
                accounts.store(state.computer.id)?.let { store -> UpdateNeededCard(state, mismatch, store::requestHostUpdate, Modifier.padding(vertical = Space.s8)) }
            } }
            // Only hidden bots: the Hidden section is the list.
            if (shown.all { roster(it.bots).isEmpty() && it.mismatch == null && hiddenBots(it.bots).isEmpty() }) item("empty") {
                // Computers that turned this phone away count as none: the way on is in Computers.
                EmptyRoster(canCreate = available.isNotEmpty(), hasComputer = states.any { !app.isStale(it, states) },
                    create = { (online.firstOrNull() ?: available.firstOrNull())?.let { newBot(it.computer.id) } }, showComputers = manage)
            }
            val search = query.trim()
            for (state in ordered) {
                val id = state.computer.id
                val store = accounts.store(id) ?: continue
                val roster = rosters[id] ?: continue
                // Search: the matching bots of every shown computer, flat, folded ones included.
                if (grouped && search.isEmpty()) item("computer:$id") {
                    ComputerHeading(state, store, computerReorder, folded = movingComputer || id in collapsed, stale = app.isStale(state, states),
                        toggle = { collapsed = if (id in collapsed) collapsed - id else collapsed + id; RosterComputers.setFolded(context, collapsed) },
                        marketplace = { marketplace(id) })
                }
                if (grouped && search.isEmpty() && (movingComputer || id in collapsed)) continue
                if (state.offersWorkflows && search.isEmpty()) {
                    val pinned = pinnedWorkflows(context, state).let { if (pins < 0) emptyList() else it }
                    items(pinned, key = { "workflow:$id:${it.id}" }) { workflow ->
                        PinnedWorkflowRow(workflow, pinned = true, onOpen = { accounts.focusWorkflows(id, workflow.id) }) {
                            WorkflowPins.toggle(context, id, workflow.id)
                            pins++
                        }
                    }
                }
                // Merged, a computer keeps its pinned workflows here; its bots are in the one list below.
                if (merged) continue
                val owner = owners[id] ?: continue
                botLines(id, roster, { owner }, menuSections(state.bots), state.supportsSections, folded, several, byStatus, search,
                    portraitStyle, rosterActions(roster) { listOf(store) })
                if (search.isEmpty()) hiddenLines(id, listOf(owner), id in openHidden, several, portraitStyle, { toggleHidden(id) }, rosterActions(roster) { listOf(store) })
            }
            if (mergedList != null && mergedBlock != null) {
                botLines(MERGED, mergedBlock, { bot -> mergedList.owner(bot)?.let { owners[it.computerId] } },
                    menuSections(ordered.flatMap { it.bots }), ordered.any { it.supportsSections }, folded, several, byStatus, search,
                    portraitStyle,
                    rosterActions(mergedBlock) { name -> ordered.filter { s -> s.bots.any { it.section == name } }.mapNotNull { accounts.store(it.computer.id) } })
                if (search.isEmpty()) hiddenLines(MERGED, ordered.mapNotNull { owners[it.computer.id] }, MERGED in openHidden, several,
                    portraitStyle, { toggleHidden(MERGED) }, rosterActions(mergedBlock) { emptyList() })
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

/** A computer's heading (and, while it needs one, its update notice) that drags to reorder the computers. */
@Composable private fun LazyItemScope.ComputerHeading(state: AppState, store: AppStore, reorder: ListReorder, folded: Boolean, stale: Boolean,
    toggle: () -> Unit, marketplace: () -> Unit) {
    val id = state.computer.id
    Column(reorderable(reorder, id)) {
        // Not synced while it needs an update: "No bots yet" wouldn't be true; nor over its Hidden section.
        ComputerSection(state, empty = state.mismatch == null && roster(state.bots).isEmpty() && hiddenBots(state.bots).isEmpty(), folded = folded, stale = stale,
            toggle = { headingTapped(ComputerHeadingTarget.Fold, toggle) }, move = { reorder.move(id, it) },
            marketplace = { headingTapped(ComputerHeadingTarget.Extensions, marketplace) }.takeIf { state.connection is LinkState.Ready && state.mismatch == null },
            drag = reorder.handle(id), dot = roster(state.bots).highestDot { it.dot },
            reconnect = { headingTapped(ComputerHeadingTarget.Reconnect) { store.reconnect() } }.takeIf { state.canReconnect })
        state.mismatch?.let { UpdateNeededCard(state, it, store::requestHostUpdate, Modifier.padding(vertical = Space.s8)) }
    }
}

/** Reports which of a computer's heading's spots took a tap or accessibility action (`computer_heading_tapped`), then does it. */
private fun headingTapped(target: ComputerHeadingTarget, action: () -> Unit) {
    Analytics.capture(AnalyticsEvent.ComputerHeadingTapped(target))
    action()
}

/**
 * A bot's computer as its row shows it. [logos]: the agent's logo marks each avatar only while the computer's bots mix
 * agents; not before hello: it names the logos, and without it every badge would be the same generic one.
 */
private class Owner(val state: AppState, val store: AppStore, val logos: Boolean)

/** What a block's rows (by their computer's id) and section headings ask of the roster. */
private class RosterActions(val toggleSection: (String) -> Unit, val rename: (String) -> Unit, val remove: (String) -> Unit,
    val newSection: (String, Bot) -> Unit, val edit: (String, Bot) -> Unit, val newSession: (String, Bot) -> Unit, val delete: (String, Bot) -> Unit)

/**
 * One block's bots (a computer's, or the merged list's under [prefix] [MERGED]): pinned ones, then each section's heading
 * with its bots (none while folded), then the bots in no section. [owner]: a row's computer; [sections]: what "Move to
 * section" offers; [several]: the list shows several computers' bots, so a row names its computer; [byStatus]: the
 * bots in no section show under a heading per status group, and drag only within theirs; [portraitStyle]: the agent's
 * picture alone, or the chosen icon with its logo in the corner.
 */
private fun LazyListScope.botLines(prefix: String, roster: RosterBlock, owner: (Bot) -> Owner?, sections: List<String>,
    supportsSections: Boolean, folded: Set<String>, several: Boolean, byStatus: Boolean, search: String,
    portraitStyle: AgentPortrait, actions: RosterActions) {
    val sectionReorder = roster.sections
    val reorder = roster.reorder
    val lines = if (search.isEmpty()) rosterLines(reorder.shown(reorder.roster), folded, sectionReorder.shown, sectionReorder.dragged != null, byStatus)
        else shownBots(reorder.roster, roster.order, search).map(RosterLine::Row)
    val rowKey = reorder.key
    items(lines, key = { "$prefix:" + if (it is RosterLine.Row) rowKey(it.bot) else it.key }) { line ->
        when (line) {
            // Folding drops the section's rows from the list; animateItem fades them out and slides the rest up.
            is RosterLine.Header -> SectionHeader(line, toggle = { actions.toggleSection(line.name) },
                actions = if (supportsSections) sectionActions(rename = { actions.rename(line.name) }, remove = { actions.remove(line.name) }) else emptyList(),
                modifier = reorderable(sectionReorder, line.name),
                drag = sectionReorder.handle(line.name),
                move = { sectionReorder.move(line.name, it) })
            RosterLine.Label -> SectionLabel(reorderable(sectionReorder, ""), sectionReorder.handle("")) { sectionReorder.move("", it) }
            is RosterLine.Status -> StatusLabel(line, Modifier.animateItem())
            is RosterLine.Row -> {
                val bot = line.bot
                val key = rowKey(bot)
                val lifted = reorder.dragged == key
                owner(bot)?.let { owner ->
                    val state = owner.state
                    val face = rosterFace(bot, state, owner.logos, portraitStyle)
                    Box(Modifier.onSizeChanged { reorder.heights[key] = it.height }
                        .then(if (lifted) Modifier.zIndex(1f).graphicsLayer { translationY = reorder.offset; scaleX = 1.02f; scaleY = 1.02f }
                            else Modifier.animateItem())) {
                        // Search shows only some bots: no reordering then.
                        val reorderable = search.isEmpty()
                        BotRowItem(bot, state, owner.store, reorder.handle(key).takeIf { reorderable }, { reorder.step(key, it) }, sections, several, face, actions)
                    }
                }
            }
        }
    }
}

/**
 * The Hidden section at the bottom of a block (a computer's, or the merged list's under [prefix] [MERGED]): its heading with
 * [owners]' hidden bots' count (no dot: a hidden bot sends no notifications) and, while [open], their dimmed rows; nothing
 * while none is hidden. Its rows don't move.
 */
private fun LazyListScope.hiddenLines(prefix: String, owners: List<Owner>, open: Boolean, several: Boolean,
    portraitStyle: AgentPortrait, toggle: () -> Unit, actions: RosterActions) {
    val hidden = hiddenRoster(owners) { it.state.bots }
    if (hidden.isEmpty()) return
    item("$prefix:hidden") {
        SectionHeader(RosterLine.Header(tr("Hidden"), hidden.size, null, folded = !open), toggle, emptyList(), Modifier.animateItem())
    }
    if (open) items(hidden, key = { (owner, bot) -> "$prefix:hidden:${owner.state.computer.id}/${bot.id}" }) { (owner, bot) ->
        Box(Modifier.animateItem()) { HiddenBotRowItem(bot, owner.state, owner.store, several, rosterFace(bot, owner.state, logos = false, portraitStyle), actions) }
    }
}

/** A hidden bot's row: dimmed, opens its chat like any; touch and hold shows it in the list again (iOS `hiddenRow`). Never the lead,
 *  which can't be hidden, so Delete is always offered. */
@Composable private fun HiddenBotRowItem(bot: Bot, state: AppState, store: AppStore, grouped: Boolean, face: RosterFace, actions: RosterActions) {
    val id = state.computer.id
    val label = spokenName(bot, state, grouped)
    Box(Modifier.fillMaxWidth().contextActions(onClick = { store.openBot(bot.id) }, preview = {
        Box(Modifier.padding(horizontal = Space.s8)) { BotRow(bot, state, face) }
    }) {
        listOf(
            MenuItem("Unhide", icon = "eye") {
                Analytics.capture(AnalyticsEvent.BotUnhiddenFromList)
                store.command("updateBot", buildJsonObject { put("id", bot.id); put("hidden", false) }, "roster:" + bot.id)
            },
        ) + sharedItems(bot, id, store, actions) + MenuItem("Delete", icon = "trash", destructive = true) { actions.delete(id, bot) }
    }.semantics { contentDescription = label }.graphicsLayer { alpha = 0.5f }) {
        BotRow(bot, state, face)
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
 * Drag-to-reorder for the roster (iOS `List.onMove`): long-press a row, then move it. The order
 * shown follows the finger until the host's synced order catches up.
 */
private class RosterReorder {
    var roster: List<Bot> = emptyList()
    /** What tells [roster]'s bots apart: the id, or in the merged list `MergedBot.key`. */
    var key: (Bot) -> String = Bot::id
    /** With Group by status on, the status group a bot moves within ([rosterStatus]); none otherwise. */
    var group: (Bot) -> StatusGroup? = { null }
    var save: (List<String>) -> Unit = {}
    var order by mutableStateOf<List<String>?>(null)
    var dragged by mutableStateOf<String?>(null)
    var offset by mutableFloatStateOf(0f)
    val heights = mutableMapOf<String, Int>()
    private val handles = mutableMapOf<String, ContextDrag>()
    private val synced: List<String> get() = roster.map(key)

    fun shown(bots: List<Bot>): List<Bot> {
        val ids = order ?: return bots
        // Dropped and synced: the host's order is the one to show again.
        if (dragged == null && ids == synced) { order = null; return bots }
        return ids.mapNotNull { id -> bots.firstOrNull { key(it) == id } } + bots.filter { key(it) !in ids }
    }

    /** One place up (-1) or down (+1), TalkBack's way to reorder; false when there's no place to go. */
    fun step(id: String, offset: Int): Boolean = moved(roster, id, offset, key, group)?.let(save) != null

    fun handle(id: String): ContextDrag = handles.getOrPut(id) {
        ContextDrag(start = { order = order ?: synced; dragged = id; offset = 0f }, move = { step -> offset += step; swap(id) }, end = {
            val dropped = order
            dragged = null; offset = 0f
            if (dropped != null && dropped != synced) save(dropped) else order = null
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
        .firstOrNull { roster[it].movesWith(roster[at]) && group(roster[it]) == group(roster[at]) } ?: return null
    return roster.map(key).toMutableList().apply { this[at] = key(roster[next]); this[next] = id }
}

private fun Bot.movesWith(other: Bot) = band == other.band && (pinned || section == other.section)

@Composable private fun BotRowItem(bot: Bot, state: AppState, store: AppStore, drag: ContextDrag?, step: (Int) -> Boolean, sections: List<String>,
    grouped: Boolean, face: RosterFace, actions: RosterActions) {
    val id = state.computer.id
    val label = spokenName(bot, state, grouped)
    val translate = translator()
    Box(Modifier.fillMaxWidth().contextActions(onClick = { store.openBot(bot.id) }, reorder = drag, preview = {
        Box(Modifier.padding(horizontal = Space.s8)) { BotRow(bot, state, face) }
    }) {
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
        // TalkBack's way to reorder (the drag needs a touch and hold, then a move).
        if (drag != null) customActions = listOf(-1 to "Move up", 1 to "Move down").map { (offset, title) ->
            CustomAccessibilityAction(translate(title)) { step(offset) }
        }
    }) {
        BotRow(bot, state, face)
    }
}

/** What TalkBack calls a roster row: its bot, and with several computers ([grouped]) which one it's on. */
@Composable private fun spokenName(bot: Bot, state: AppState, grouped: Boolean): String =
    if (grouped) fill(tr("{bot} on {computer}"), "bot" to bot.name, "computer" to state.hostName) else bot.name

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

/** One bot: avatar with its needs-you badge and [face], name and day, then the live activity or last message and its chat's dot. */
@Composable internal fun BotRow(bot: Bot, state: AppState, face: RosterFace = RosterFace.Character) {
    Row(Modifier.fillMaxWidth().padding(vertical = Space.s10), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        AvatarWithStatus(bot, state.bots, 46.dp, face)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    if (bot.pinned) Symbol("pin.fill", size = 13.dp, tint = Palette.tertiary)
                    Text(bot.name, Modifier.weight(1f, fill = false), style = Type.body.semibold, color = Palette.text, maxLines = 1,
                        overflow = TextOverflow.Ellipsis)
                    bot.ownedBy?.let { OnComputer(it) }
                    if (state.screen?.agentBot == bot.id) Symbol("cursorarrow.motionlines", size = 14.dp, tint = Palette.accent,
                        contentDescription = tr("Using the computer"))
                }
                Spacer(Modifier.width(Space.s8))
                if (bot.lastAt > 0) Text(appFormat().day(bot.lastAt), style = Type.subheadline,
                    color = if (bot.dot != null) Palette.text else Palette.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Box(Modifier.weight(1f)) { Preview(bot, state) }
                // Its chat's dot, said (iOS `BotRow`).
                bot.dot?.let { NotificationDotView(it) }
            }
        }
    }
}

/** What goes on, the most pressing first ([botLine]), otherwise the last message (Grok Bot row behavior). */
@Composable private fun Preview(bot: Bot, state: AppState) {
    val line = botLine(bot, translator())
    val owner = bot.ownedBy
    when {
        owner?.reach == "away" -> Text(fill(tr("{computer} is away"), "computer" to owner.computer), style = Type.subheadline, color = Palette.secondary,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        line != null -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            val color = if (line.kind == BotLineKind.NeedsYou) Palette.warning else Palette.secondary
            when (line.kind) {
                BotLineKind.NeedsYou -> ThinkingOrb(ThinkingOrbState.Listening, 16.dp, color)
                BotLineKind.Working -> ThinkingOrb(size = 13.dp, color = color)
                BotLineKind.Waiting -> Unit
            }
            Text(line.text, style = Type.subheadline, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        bot.status == "failed" -> Text(messagePreview(bot.lastLine() ?: tr("Something went wrong")), style = Type.subheadline, color = Palette.danger,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        else -> Text(messagePreview(bot.lastLine() ?: if (bot.kind == "group") fill(tr("{count} bots"), "count" to "${bot.memberCount}")
            else "${backendName(state, bot.backend)} · ${bot.folderName ?: tr("Own folder")}"),
            style = Type.subheadline, color = Palette.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The bot's newest message as the list shows it: the user's own says so in the app's language. */
@Composable private fun Bot.lastLine(): String? = lastLine(translator())

internal fun Bot.lastLine(translate: (String) -> String): String? {
    val mine = lastMessage?.takeIf { lastMine && it.startsWith("You: ") } ?: return lastMessage
    return fill(translate("You: {text}"), "text" to mine.removePrefix("You: "))
}

/** The first non-empty line, without Markdown markers (CodyncKit `MessagePreview`). */
internal fun messagePreview(text: String): String {
    val first = text.lines().map(String::trim).firstOrNull(String::isNotEmpty).orEmpty()
    return first.dropWhile { it in "#>-* " }.replace("**", "").replace("`", "")
}

@Composable private fun EmptyRoster(canCreate: Boolean, hasComputer: Boolean, create: () -> Unit, showComputers: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = Space.s40), horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.s14)) {
        CharacterAvatar("cloud", "green", 72.dp)
        Text(tr("No bots yet"), style = Type.title3.semibold, color = Palette.text)
        Text(tr(if (hasComputer) "Create a bot for each kind of work — a reviewer, a fixer, a docs writer — and point it at a project."
            else "Ask one of your account's computers for access, or pair one with its code."),
            style = Type.subheadline, color = Palette.secondary, textAlign = TextAlign.Center)
        if (canCreate) PrimaryButton("Create your first bot", action = create)
        else if (!hasComputer) PrimaryButton("Computers", action = showComputers)
    }
}

/** The account capsule: who's signed in, opening the account sheet. */
@Composable internal fun AccountSwitcherButton(state: AccountContext, open: () -> Unit) {
    val (source, pressed) = rememberPress()
    val account = state.account.current?.title ?: tr("Local pairing")
    val label = tr("Switch account")
    Row(Modifier.height(44.dp).glass(Capsule(), pressed = pressed)
        .clickable(source, null, role = Role.Button, onClick = open)
        .semantics { contentDescription = label; stateDescription = account }
        .padding(start = Space.s8, end = Space.s12), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s4)) {
        AccountAvatar(state, 30.dp)
        Symbol("chevron.down", size = 21.dp, tint = Palette.secondary)
    }
}

@Composable private fun NewMenuButton(enabled: Boolean, groupEnabled: Boolean, newBot: () -> Unit, newGroup: () -> Unit) {
    DropdownMenu({
        listOf(MenuItem("New bot", icon = "plus", action = newBot),
            MenuItem("New group chat", icon = "person.2", enabled = groupEnabled, action = newGroup))
    }, Modifier.size(44.dp).glass(Capsule()), enabled = enabled, label = "New") {
        Symbol("plus", Modifier.graphicsLayer { alpha = if (enabled) 1f else 0.35f }, size = 30.dp, tint = Palette.text)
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
