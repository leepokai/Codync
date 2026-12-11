package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.BotDraft
import com.codync.android.core.LinkState
import com.codync.android.core.WorkTask
import com.codync.android.core.hasLibrary
import com.codync.android.design.*
import java.io.IOException
import kotlinx.coroutines.delay

/** The details sheet's pages, as on the desktop inspector (iOS `BotDetailsView.Tab`). */
enum class DetailsTab(val title: String) {
    Details("Details"), Computer("Computer"), Library("Library"), Memory("Memory"), Settings("Settings")
}

/**
 * What to open the details sheet on (iOS `DetailsRequest`): a page (Details, the bot's timeline, unless said), a routine's
 * editor on the Details page, another bot's details than the chat's (a group member's, from its notice), or one of the
 * bot's threads pushed over them ([thread], a task id: a plan's notice in the chat).
 */
internal data class DetailsRequest(val tab: DetailsTab = DetailsTab.Details, val routineId: String? = null, val botId: String? = null,
    val thread: String? = null) {
    companion object {
        /** [botId]'s fallbacks, from a failure they could have carried: the Agent section of its Settings page. */
        fun fallbacks(botId: String) = DetailsRequest(DetailsTab.Settings, botId = botId)
    }
}

/** The sheet's pages: the details, and the thread chats of the bot's tasks pushed over them. */
private sealed interface DetailsPage {
    data object Root : DetailsPage
    data class Thread(val taskId: String) : DetailsPage
}

/**
 * A bot's details (iOS `BotDetailsView`): who it is, then what it does (Details), its computer, library, memory and how it
 * is set up (Settings). Settings save as you edit. A row of a task a thread has or had pushes its thread chat inside the
 * sheet ([ThreadChat]); back returns to the details. `openCard`: the chat at the card a task that needs you waits on
 * (null where that chat isn't under the details: its thread opens). `openArtifact`: an artifact picked in the Library, for the chat's viewer.
 */
@Composable internal fun BotDetailsView(bot: Bot, request: DetailsRequest, state: AppState, store: AppStore, openCard: ((WorkTask) -> Unit)?,
    openArtifact: (OpenArtifact) -> Unit) {
    AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.BotDetails))
    val dismiss = LocalDismissModal.current
    var tab by remember(request) { mutableStateOf(request.tab) }
    // A notice's routine opens its editor once, not again each time the Details page comes back.
    var routineId by remember(request) { mutableStateOf(request.routineId) }
    val saved = BotDraft.from(bot)
    var draft by rememberBotDraft(saved, state)
    var template by remember { mutableStateOf<BotDraft?>(null) }
    // The memory page's data and the tab picked on it, up here since its tabs are pinned with the sheet's.
    val memory = remember(bot.id, store) { MemoryModel(bot.id, store) }
    val online = state.actualConnection is LinkState.Ready
    // What the last save said, on the page where it was made (iOS `saveError`); one that fails after the page closed
    // shows over the app instead.
    var saveError by remember(bot.id) { mutableStateOf<String?>(null) }
    val shown = remember { mutableStateOf(true) }
    DisposableEffect(Unit) { onDispose { shown.value = false } }
    // Saves a moment after the last change, like the desktop inspector. Keyed on the saved bot too: an edit made while
    // the previous save was still out (and so skipped) is sent once that save lands.
    LaunchedEffect(draft, online, saved) {
        if (!online || !draft.isValid || draft == saved) return@LaunchedEffect
        delay(600)
        store.saveSettings(draft) { error -> if (shown.value) saveError = error else error?.let { store.showError(IOException(it)) } }
    }
    val tabs = listOfNotNull(DetailsTab.Details, DetailsTab.Computer, DetailsTab.Library.takeIf { hasLibrary(state.hello?.text("version")) }, DetailsTab.Memory, DetailsTab.Settings)
    // The tasks whose threads are pushed over the details: one opened from them, then those its plan links opened over
    // it (as iOS pushes them). The system back (and its gesture) returns to the one before, then to the details.
    var threads by remember(request) { mutableStateOf(listOfNotNull(request.thread)) }
    val back = { threads = threads.dropLast(1) }
    NavStack(listOf<DetailsPage>(DetailsPage.Root) + threads.map(DetailsPage::Thread), key = { (it as? DetailsPage.Thread)?.taskId.orEmpty() }, pop = back) { page ->
        when (page) {
            // An older thread of the bot's opens here too; a fallback a thread's failure offers is on the Settings page under it.
            is DetailsPage.Thread -> ThreadChat(state.withOlder(bot), page.taskId, state, store, inDetails = true, openDetails = { threads = emptyList(); tab = it.tab },
                openArtifact = openArtifact, openThread = { threads = openPlanLink(bot, it, threads, it) }, back = back)
            DetailsPage.Root -> Column(Modifier.fillMaxSize().background(Palette.background)) {
                // The corner buttons have a bar of their own, so the page scrolls under the pinned tabs, never under them.
                Row(Modifier.fillMaxWidth().padding(top = 14.dp, end = 14.dp, bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                    // The bot as it's saved, as on the iPhone.
                    CornerButton("Create template", "square.and.arrow.up") { template = saved }
                    CornerButton("Close details", "xmark", dismiss)
                }
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(bottom = 24.dp)) {
                    item("identity") { Identity(bot, state) }
                    stickyHeader("tabs") {
                        Column(Modifier.fillMaxWidth().background(Palette.background).padding(horizontal = 20.dp, vertical = 8.dp),
                            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            TabChoice(tab, tabs.map { it to it.title }, { tab = it })
                            if (tab == DetailsTab.Memory) MemoryTabs(bot.id, memory, state)
                        }
                    }
                    item("page") {
                        CompositionLocalProvider(LocalCardStyle provides CardStyle.Outlined) {
                            Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 12.dp)) {
                                when (tab) {
                                    DetailsTab.Details -> {
                                        WorkTimeline(bot, state, store, routineId, openCard, openSettings = { tab = DetailsTab.Settings },
                                            openChat = { group -> dismiss(); store.openBot(group) }) { threads = listOf(it.id) }
                                        LaunchedEffect(Unit) { routineId = null }
                                    }
                                    DetailsTab.Computer -> BotComputerTab(bot, state, store, draft.computer, online) { on -> draft = draft.copy(computer = on) }
                                    DetailsTab.Library -> LibraryView(bot, state, store, openArtifact)
                                    DetailsTab.Memory -> MemoryCard(bot.id, memory, state, store)
                                    DetailsTab.Settings -> BotSettingsForm(state, store, draft, { draft = it }, inDetails = true, error = saveError)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    CodyncSheet(template, { template = null }) { BotTemplateView(it) }
}

/** The bot's avatar and name, and what runs it. */
@Composable private fun Identity(bot: Bot, state: AppState) {
    Column(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 6.dp, bottom = 10.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(Modifier.padding(bottom = 10.dp)) {
            BotAvatar(bot, state.bots, 72.dp)
            if (bot.lead) Box(Modifier.align(Alignment.BottomEnd).size(28.dp), contentAlignment = Alignment.Center) {
                LeadAgentBadge(28.dp, interactive = true)
            }
        }
        Text(bot.name, style = Type.title3.semibold, color = Palette.text, textAlign = TextAlign.Center)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            AgentIcon(agentRegistry(state, bot.backend), 13.dp)
            Text(backendName(state, bot.backend) + bot.model?.let { " · $it" }.orEmpty(), style = Type.footnote, color = Palette.secondary)
        }
    }
}

/** Grok Bot's corner buttons: the page color, ringed by a soft shadow. */
@Composable private fun CornerButton(title: String, symbol: String, action: () -> Unit) {
    val label = tr(title)
    Box(Modifier.size(36.dp).shadow(1.dp, CircleShape).background(Palette.background, CircleShape).plainButton(action = action)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Symbol(symbol, size = 17.dp, tint = Palette.text)
    }
}
