package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.zIndex
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.ComputerSelection
import com.codync.android.core.MergedBot
import com.codync.android.core.NotificationDot
import com.codync.android.core.highestDot
import com.codync.android.core.threadsDot
import com.codync.android.design.*
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.emptyFlow

internal enum class AppTab { Bots, Threads, More }

/**
 * The row of tabs over Bots, Threads and More (at [extensions]), with the bot list or the thread list in the [drawer] at their left
 * (iOS `RootView.tabs`): every tab stays alive, and the row gives way to a keyboard, to a page over a tab's chat or thread, whose own way
 * back is at the top, and while the chat or the thread is read back.
 */
@Composable internal fun MainTabs(app: AccountContext, states: List<AppState>, accounts: AccountStore, account: () -> Unit, manage: () -> Unit,
    newBot: (String) -> Unit, newGroup: (String) -> Unit, edit: (String, Bot) -> Unit, extensions: ExtensionsPlace, onExtensions: (ExtensionsPlace) -> Unit,
    tab: AppTab, onTab: (AppTab) -> Unit, drawer: Drawer = rememberDrawer(), chat: @Composable (AppState, ChatOnTabs) -> Unit) {
    val context = LocalContext.current
    var hidden by remember { mutableStateOf(RosterComputers.hidden(context)) }
    val shownIds = ComputerSelection(states.map { it.computer.id }, hidden).shown
    // What the lists and the extensions are drawn from: a bot's reply coming in changes nothing there.
    val plain = rememberUnchanged(states.map(AppState::withoutRows))
    val listed = rememberUnchanged(plain.withEachGroupOnce(shownIds))
    val shown = remember(listed, shownIds) { listed.filter { it.computer.id in shownIds } }
    val create = remember(app, plain, newBot, newGroup) { newChats(app, plain, newBot, newGroup) }
    val chats = botsTabChats(app, accounts, states, listed, shownIds)
    val own = chats.firstOrNull()
    val back = chatsBack(chats, tab, onTab, accounts)
    // The computers the bot list leaves out and each one's section order (the list loads it), which Threads follows too.
    val sectionOrders = remember(app.contextId) { mutableStateMapOf<String, List<String>>() }
    // The bot list's layout and, with Group by computer off, how its computers' bots interleave: Threads follows them too.
    var byComputer by remember { mutableStateOf(BotListLayout.byComputer(context)) }
    var mergedOrder by remember(app.contextId) { mutableStateOf(MergedBotOrder.load(context, app.contextId)) }
    val threads by remember(shown, byComputer, mergedOrder) { derivedStateOf {
        threadRoster(shown, mergedOrder.takeUnless { byComputer }) { sectionOrders[SectionOrders.key(app.contextId, it)].orEmpty() }
    } }
    val starts = threadStarts(threads, shown)
    val threadsPage = remember(app.threads, states) { app.threads.page(states) }
    // The new thread's box is to take the keyboard, once.
    var typesThread by remember { mutableStateOf(false) }
    val startThread = { by: NewThreadPlace ->
        Analytics.capture(AnalyticsEvent.NewThreadOpened(by))
        drawer.close(DrawerEnd.New)
        // A thumb down at the tabs may only be looking.
        typesThread = by != NewThreadPlace.Tab
        accounts.startThread()
    }
    LaunchedEffect(tab, drawer.isShown) { drawer.turnTo(if (tab == AppTab.Threads) DrawerList.Threads else DrawerList.Bots) }
    // Another tab came to the front; as the phone is turned none does.
    var front by remember { mutableStateOf(tab) }
    LaunchedEffect(tab) {
        if (front == AppTab.Threads && tab != AppTab.Threads) accounts.leaveThreads()
        front = tab
    }
    // A page over the one the tab opens with.
    val covering = when (tab) {
        AppTab.Bots -> chats.size > 1
        AppTab.Threads -> threadsPage is ThreadsPage.Thread && app.threads.over.isNotEmpty()
        AppTab.More -> false
    }
    val chatReading = remember { ReadingBack() }
    val threadReading = remember { ReadingBack() }
    val filter = remember(listed, hidden, shownIds, manage) { ComputerFilter(listed, hidden, { hidden = it; RosterComputers.setHidden(context, it) },
        { for (state in listed) if (state.computer.id in shownIds) accounts.store(state.computer.id)?.reconnect() }, manage) }
    // The chat and the thread of the other two count themselves.
    if (tab == AppTab.More) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.More))
    val taps = remember { MutableSharedFlow<Unit>(extraBufferCapacity = 1) }
    // The tab in front, tapped again: a new thread, or back to the first page, and there already to its start (iOS `RootView.choose`).
    val pick: (AppTab) -> Unit = { picked ->
        when {
            picked != tab -> onTab(picked)
            picked == AppTab.Threads -> startThread(NewThreadPlace.Tab)
            picked == AppTab.More && extensions.page != ExtensionsPage.Cards -> onExtensions(extensions.copy(page = ExtensionsPage.Cards))
            else -> taps.tryEmit(Unit)
        }
    }
    val density = LocalDensity.current
    val typing = keyboardUp()
    val gap = tabRowGap()
    val room = gap + TAB_ROW_HEIGHT
    // A chat and a thread have what waits for access over their box; every other page over the row.
    val overBox = when (tab) {
        AppTab.Bots -> own != null
        AppTab.Threads -> threadsPage is ThreadsPage.Thread || threadsPage == ThreadsPage.New && starts.any
        AppTab.More -> false
    }
    val waiting = app.access.isNotEmpty() && !overBox
    var waitingHeight by remember { mutableStateOf(0.dp) }
    // Over the cards' search box, where that shows.
    val searching = tab == AppTab.More && extensions.page == ExtensionsPage.Cards && extensions.shown(plain, app) != null
    // A list's last row scrolls clear of the row, of the fade over it and of what waits there.
    val barSpace = room + Space.s32 + if (waiting) waitingHeight + Space.s8 else 0.dp
    // Every bot the drawer lists: the button that opens it speaks for those whose chat the Bots tab doesn't have.
    val bots = shown.flatMap { state -> roster(state.bots).map { MergedBot(state.computer.id, it) } }
    val others = bots.filterNot { it.isIn(own) }.highestDot { it.bot.dot }
    // A list that stands beside the page has no button.
    val listButton: (@Composable () -> Unit)? = if (drawer.stands) null else ({ DrawerButton(DrawerList.Bots.title, others, drawer::open) })
    val outdated = rememberUnchanged(plain.outdated(shownIds, own?.computerId))
    // What waits for access, over the box of the page a tab opens with.
    val requests: @Composable () -> Unit = { AccessBanners(app, accounts, app.access.isNotEmpty(), Modifier.padding(bottom = Space.s8)) }
    // Over a tab's first page a swipe is Back.
    val swipes = if (tab == AppTab.More) extensions.page == ExtensionsPage.Cards else !covering
    DrawerStage(drawer, swipes, bots = {
        ListInDrawer(app, accounts, drawer, AnalyticsScreen.Bots) {
            BotListView(app, listed, accounts, drawer, own.takeIf { tab == AppTab.Bots }, account, manage, create, edit,
                hidden, filter.setHidden, sectionOrders, byComputer, { byComputer = it; BotListLayout.setByComputer(context, it) },
                mergedOrder) { mergedOrder = it; MergedBotOrder.save(context, app.contextId, it) }
        }
    }, threads = {
        ListInDrawer(app, accounts, drawer, AnalyticsScreen.AllWork) {
            ThreadListView(app, account, threads, shown, filter, accounts, drawer, app.threads.shown, start = { startThread(NewThreadPlace.Drawer) }.takeIf { starts.any })
        }
    }) {
        Box(Modifier.fillMaxSize()) {
            TabLayer(tab == AppTab.Bots, taps) {
                BotsTab(chats, states, ChatOnTabs(listButton, room, notices = { if (!drawer.stands) NoticesOverChat(outdated, accounts) }, requests = requests,
                    reading = chatReading), back, none = {
                    if (app.removedChat != null) RemovedComputerPage(listButton, barSpace)
                    else NoChatPage(app, states, shownIds, outdated, accounts, listButton, create, manage, barSpace)
                }, chat)
            }
            TabLayer(tab == AppTab.Threads, taps) {
                val leading: (@Composable () -> Unit)? = if (drawer.stands) null else ({ DrawerButton(DrawerList.Threads.title, app.threads.others(threads), drawer::open) })
                ThreadsTab(app, threadsPage, states, shown, starts, accounts, ChatOnTabs(leading, room, requests = requests, reading = threadReading), barSpace,
                    typesThread, typed = { typesThread = false })
            }
            TabLayer(tab == AppTab.More, taps) { ExtensionsTab(app, listButton, plain, accounts, extensions, onExtensions, barSpace) }
            // Over the layer in front, which is raised itself.
            Box(Modifier.fillMaxSize().zIndex(2f)) {
                AccessBanners(app, accounts, waiting && !covering, Modifier.align(Alignment.BottomCenter)
                    .then(if (searching) Modifier.overKeyboard(room).padding(bottom = SEARCH_ROOM) else Modifier).padding(bottom = room + Space.s8)) {
                    waitingHeight = with(density) { it.toDp() }
                }
                val readBack = when (tab) { AppTab.Bots -> chatReading.isOn; AppTab.Threads -> threadReading.isOn; AppTab.More -> false }
                AnimatedVisibility(!covering && !typing && !readBack, Modifier.align(Alignment.BottomCenter).padding(bottom = gap),
                    fadeIn(Motion.fade()) + slideInVertically(Motion.layoutOffset) { it }, fadeOut(Motion.fade()) + slideOutVertically(Motion.layoutOffset) { it }) {
                    // A dot, no count: what waits on a tab behind the one in front. On More the button to the bot list has the other bots.
                    val botsDot = when (tab) {
                        AppTab.Bots -> null
                        AppTab.Threads -> bots.highestDot { it.bot.dot }
                        AppTab.More -> bots.firstOrNull { it.isIn(own) }?.bot?.dot
                    }
                    val threadDot = threadsDot(threads) { it.bot }.takeIf { tab != AppTab.Threads }
                    val extensionsDot = NotificationDot.NeedsYou.takeIf { tab != AppTab.More && plain.any(AppState::runWaits) }
                    TabRow(tab, listOf(TabItem(AppTab.Bots, "Bots", "bot", dot = tabDot(botsDot)),
                        TabItem(AppTab.Threads, "Threads", "checklist", "checklist.bold", tabDot(threadDot)),
                        TabItem(AppTab.More, "More", "circle.grid.2x2", "circle.grid.2x2.fill", tabDot(extensionsDot))), pick)
                }
            }
        }
    }
}

/** Closes the page on top of the Bots tab's [chats]: back to the one under it, or to the Threads tab where it was opened from the thread there. */
@Composable private fun chatsBack(chats: List<ShownChat>, tab: AppTab, onTab: (AppTab) -> Unit, accounts: AccountStore): () -> Unit {
    var before by remember { mutableStateOf(chats) }
    var fromThread by remember { mutableStateOf<ShownChat?>(null) }
    // It comes while the thread is still in front.
    if (chats != before) {
        val opened = if (tab == AppTab.Threads) chats.drop(1).lastOrNull { it !in before } else null
        fromThread = opened ?: fromThread?.takeIf(chats::contains)
        before = chats
    }
    return {
        if (chats.last() == fromThread) onTab(AppTab.Threads)
        accounts.closeChat()
    }
}

/** One of the drawer's lists over what waits for access; it counts as [screen] while the drawer is open on it. Beside the page for good it
 *  has neither: the page has what waits too. */
@Composable private fun ListInDrawer(app: AccountContext, accounts: AccountStore, drawer: Drawer, screen: AnalyticsScreen, list: @Composable () -> Unit) {
    if (LocalTabShown.current && !drawer.stands) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(screen))
    Column {
        Box(Modifier.weight(1f)) { list() }
        AccessBanners(app, accounts, app.access.isNotEmpty() && !drawer.stands, Modifier.navigationBarsPadding().padding(bottom = Space.s8))
    }
}

/**
 * The requests for access that still wait after their sheet closed, with the code to check, until the computer answers (iOS
 * `AccessBanners`). What is around them makes room for them as they come and go; [measured] hears how high they are.
 */
@Composable private fun AccessBanners(app: AccountContext, accounts: AccountStore, visible: Boolean, modifier: Modifier = Modifier, measured: (Int) -> Unit = {}) {
    val tickets = lastOf(app.access.values.sortedBy { it.requestId }.ifEmpty { null }).orEmpty()
    AnimatedVisibility(visible, modifier, fadeIn(Motion.fade()) + expandVertically(Motion.layoutSize), fadeOut(Motion.fade()) + shrinkVertically(Motion.layoutSize)) {
        Column(Modifier.onSizeChanged { measured(it.height) }, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
            for (ticket in tickets) key(ticket.computerId) {
                AccessBanner(ticket, app.cloudComputers.firstOrNull { it.computerId == ticket.computerId }?.name ?: tr("Your computer"),
                    cloud = app.cloudOf(ticket.computerId) != null) { accounts.cancelAccess(ticket.computerId) }
            }
        }
    }
}

/** One tab's content, which knows whether it shows ([LocalTabShown]), hears the [taps] that ask for its start and rests behind
 *  another; as it hides, a field in it lets go of the keyboard. */
@Composable internal fun TabLayer(selected: Boolean, taps: Flow<Unit> = emptyFlow(), content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().tabLayer(selected)) {
        CompositionLocalProvider(LocalTabShown provides selected, LocalStandsStill provides !selected, LocalTabTaps provides taps) {
            OnLeave(LocalFocusManager.current) { it.clearFocus() }
            content()
        }
    }
}

private val LocalTabTaps = staticCompositionLocalOf<Flow<Unit>> { emptyFlow() }

/** Runs [scroll] as the tab this page is in, already in front, is tapped again: back to the page's start (iOS `toStart`). */
@Composable internal fun ReturnsToStart(scroll: suspend () -> Unit) {
    val taps = LocalTabTaps.current
    val shown = LocalTabShown.current
    // The latest tap alone, and a finger on the list ends its scroll without ending this.
    LaunchedEffect(taps, shown) { if (shown) taps.collectLatest { scroll() } }
}

/** One tab's content: visible and interactive only while selected; the other sits under it, deaf to touches. */
private fun Modifier.tabLayer(selected: Boolean): Modifier = zIndex(if (selected) 1f else 0f)
    .graphicsLayer { alpha = if (selected) 1f else 0f }
    .then(if (selected) Modifier else Modifier.clearAndSetSemantics {}.pointerInput(Unit) {
        awaitPointerEventScope { while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() } }
    })

/** A tab's [dot] as the row draws it, said in the user's language; none when all is seen. */
@Composable private fun tabDot(dot: NotificationDot?): TabDot? = dot?.let { TabDot(it.color, tr(it.label), it.accessibilityId) }

/** What is free under the row of tabs: what the system keeps at the end of the window, or a little. */
@Composable internal fun tabRowGap(): Dp = maxOf(Space.s8, WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())

/** As far up as a keyboard reaches over the [room] of the row of tabs, which gives way to it. */
@Composable internal fun Modifier.overKeyboard(room: Dp): Modifier = windowInsetsPadding(WindowInsets.ime.exclude(WindowInsets(bottom = room)))
