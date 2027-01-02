package com.codync.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.ThreadReference
import com.codync.android.core.WorkTask
import com.codync.android.design.*

/** A page on the Threads tab's stack: which it is, not what it shows, since one that slides away is still drawn. */
private sealed interface StackPage {
    val key: String

    /** The page a new thread starts from, or the wait for one. */
    data object Without : StackPage { override val key: String get() = "new" }

    /** The tab's thread, or with [linked] one that a plan's link opened over it. [opening]: as [ThreadsPlace] counts them. */
    data class Thread(val computerId: String, val botId: String, val taskId: String, val linked: Boolean = false, val opening: Int = 0) : StackPage {
        override val key: String get() = "$computerId/$botId/$taskId/$linked/$opening"
        val reference: ThreadReference get() = ThreadReference(computerId, botId, ThreadReference.Name.Task(taskId))
    }
}

/**
 * The Threads tab (iOS `ThreadsTab`): the thread opened last, or a new one, which stands on the tab as [own] says ([page]), then the threads
 * its plan's links opened over it. The other threads are in the drawer at its left ([ThreadListView]). [states]: the computers with their
 * chats' rows; [shown]: those that the list shows. A new thread starts from what [starts] has; [typing] and [typed]: [NewThreadPage].
 */
@Composable internal fun ThreadsTab(app: AccountContext, page: ThreadsPage, states: List<AppState>, shown: List<AppState>, starts: ThreadStarts,
    accounts: AccountStore, own: ChatOnTabs, bottomInset: Dp, typing: Boolean, typed: () -> Unit) {
    val place = app.threads
    val first = (page as? ThreadsPage.Thread)?.let { StackPage.Thread(it.of.state.computer.id, it.of.bot.id, it.task.id, opening = place.opening) }
    val stack: List<StackPage> = if (first == null) listOf(StackPage.Without) else listOf(first) + place.over.map { first.copy(taskId = it, linked = true, opening = 0) }
    val back = accounts::closeLinkedThread
    NavStack(stack, key = StackPage::key, pop = back) { top ->
        when (top) {
            // As on the Bots tab, it is read only in front of the stack.
            is StackPage.Thread -> CompositionLocalProvider(LocalStandsAside provides (LocalStandsAside.current || top != stack.last())) {
                ThreadPage(top, states, accounts, if (top.linked) ChatOnTabs({ GlassBackButton(back) }) else own,
                    last = place.task.takeIf { place.last == top.reference }, back)
            }
            StackPage.Without -> {
                // As it goes it is still the page it was.
                val without = lastOf(page.takeUnless { it is ThreadsPage.Thread })
                if (without == ThreadsPage.New && starts.any) NewThreadPage(app, starts, states, accounts, own, typing, typed)
                else NoThreadPage(shown, waits = without == ThreadsPage.Awaited || shown.waitForStarts(), own.leading, bottomInset)
            }
        }
    }
    // Looked for once somebody is there to wait for it, again as its computer has more to say.
    val awaited = place.awaited
    if (awaited != null && LocalTabShown.current) LaunchedEffect(awaited, states.held(awaited) != null, states.listed(awaited)) { accounts.findThread() }
    // Its bot is gone: from then on the tab goes on without it.
    val lost = place.shown != null && page == ThreadsPage.New
    LaunchedEffect(lost) { if (lost) accounts.leaveLostThread() }
}

/** [page]'s thread, with its bot's details over it on demand (the desktop's panel). */
@Composable private fun ThreadPage(page: StackPage.Thread, states: List<AppState>, accounts: AccountStore, tabs: ChatOnTabs, last: WorkTask?,
    back: () -> Unit) {
    // A page that slides away keeps its bot, gone or not.
    val of = lastOf(states.holder(page.reference)) ?: return
    val store = lastOf(accounts.store(page.computerId)) ?: return
    var details by remember { mutableStateOf<DetailsRequest?>(null) }
    var viewing by remember { mutableStateOf<OpenArtifact?>(null) }
    // It draws over the whole app, so it closes with the tab, as a sheet does (a notification opens another bot's chat on the Bots tab).
    val onScreen = LocalTabShown.current
    LaunchedEffect(onScreen) { if (!onScreen) viewing = null }
    // The box of threads without a bot has no details.
    ThreadChat(of.bot, page.taskId, of.state, store, tabs, openDetails = if (of.bot.plain) null else { request -> details = request },
        openArtifact = { viewing = it }, openThread = { accounts.openLinkedThread(of.bot, it) }, back = back,
        openChat = { store.openChat(of.bot, it) }, last = last)
    CodyncSheet(details, { details = null }) { request ->
        BotDetailsView(of.bot, request, of.state, store, openCard = null) { viewing = it }
    }
    ArtifactLayer(viewing) { open -> ArtifactViewer(open, of.bot, of.state, store) { viewing = null } }
}

/** The tab while it [waits] for what a computer is still to send, or none can start a thread. */
@Composable private fun NoThreadPage(shown: List<AppState>, waits: Boolean, leading: (@Composable () -> Unit)?, bottomInset: Dp) {
    val summary = connectionSummary(shown)
    Box(Modifier.fillMaxSize()) {
        HeaderStage(bottomInset, { ListHeader(leading, tr("Threads"), TitleLine.Words(summary.filled(tr(summary.template)))) }) { room ->
            NoThreads(waits, Modifier.fillMaxSize().padding(room))
        }
        TabRowGround(tabRowGap(), Modifier.align(Alignment.BottomCenter))
    }
}

/** What stands where threads would, on the tab and in its list: it [waits] for some that are still on their way, or there are none. */
@Composable internal fun NoThreads(waits: Boolean, modifier: Modifier) {
    if (waits) Box(modifier, contentAlignment = Alignment.Center) { Spinner(28.dp) }
    else EmptyState("checklist", "No threads right now", modifier, message = "Tasks your bots work on show up here.")
}
