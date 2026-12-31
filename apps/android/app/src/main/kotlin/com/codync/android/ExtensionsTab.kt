package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.ExtensionLine
import com.codync.android.core.LinkState
import com.codync.android.core.NotificationDot
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/** A page of the Extensions tab: its cards, or what one of them opens over them. [screen]: what it counts as. */
internal enum class ExtensionsPage(val title: String, val icon: String, val screen: AnalyticsScreen) {
    Cards("Extensions", "square.grid.2x2", AnalyticsScreen.Extensions),
    Workflows("Workflows", "workflow", AnalyticsScreen.Workflows),
    Browser("Browser", "globe", AnalyticsScreen.BrowserSessions),
    Network("Network", "codync.network", AnalyticsScreen.Network),
    Marketplace("Extensions", "square.grid.2x2", AnalyticsScreen.Marketplace),
}

/** Where the Extensions tab is: its [page], and the [computer] picked for the ones about one computer. */
internal data class ExtensionsPlace(val page: ExtensionsPage = ExtensionsPage.Cards, val computer: String? = null) : java.io.Serializable {
    /** The computer its pages show: the last active one while none is picked, or once that one is gone. */
    fun shown(states: List<AppState>, app: AccountContext): AppState? =
        states.firstOrNull { it.computer.id == computer } ?: states.firstOrNull { it.computer.id == app.currentComputerId }
}

/**
 * The Extensions tab (iOS `ExtensionsTab`): a card for each thing a computer has beside its bots, opening its page over the
 * cards ([go] moves it from [place]), which have [leading] at the top left. Workflows, Network and Extensions (its
 * agents, connectors and skills) are one computer's, picked at the top right for all three; Browser lists every computer's.
 */
@Composable internal fun ExtensionsTab(app: AccountContext, leading: @Composable () -> Unit, states: List<AppState>, accounts: AccountStore,
    place: ExtensionsPlace, go: (ExtensionsPlace) -> Unit, bottomInset: Dp) {
    val state = place.shown(states, app)
    val store = accounts.store(state?.computer?.id)
    val back = { go(place.copy(page = ExtensionsPage.Cards)) }
    val several = states.size > 1
    val picker: @Composable () -> Unit = {
        if (state != null && several) ComputerPicker(states, state, Modifier.size(HEADER_BUTTON).glass(Capsule()), AppState::runWaits) { id ->
            // On its list, not on the workflow a link left it on.
            accounts.store(id)?.showWorkflow(null)
            go(place.copy(computer = id))
        }
    }
    val header: @Composable (ExtensionsPage) -> Unit = { page ->
        val named = state?.takeIf { page != ExtensionsPage.Cards || several }
        ListHeader({ if (page == ExtensionsPage.Cards) leading() else GlassBackButton(back) }, tr(page.title),
            named?.let { TitleLine.Name(it.hostName) }, actions = if (several) ({ picker() }) else null)
    }
    NavStack(listOf(ExtensionsPage.Cards, place.page).distinct(), key = { it }, pop = back, Modifier.fillMaxSize()) { page ->
        // The cards count with their tab.
        if (page != ExtensionsPage.Cards && LocalTabShown.current) AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(page.screen))
        when {
            page == ExtensionsPage.Browser -> BrowserManager(states, accounts, bottomInset, back)
            state == null || store == null -> HeaderStage(bottomInset, { header(page) }) {
                EmptyState(ExtensionsPage.Cards.icon, "No computer yet", Modifier.fillMaxSize())
            }
            else -> key(state.computer.id) {
                when (page) {
                    ExtensionsPage.Workflows -> WorkflowsView(state, store, bottomInset, back, picker)
                    ExtensionsPage.Network -> HeaderStage(bottomInset, { header(page) }) { room -> NetworkPage(state.network, store, room) }
                    ExtensionsPage.Marketplace -> MarketplaceView(state, store, bottomInset) { header(page) }
                    else -> HeaderStage(bottomInset, { header(page) }) { room ->
                        ExtensionCards(state, store, states, room) {
                            if (it == ExtensionsPage.Workflows) store.showWorkflow(null)
                            go(place.copy(page = it))
                        }
                    }
                }
            }
        }
    }
}

/** The cards: a name, one line that says what would make somebody open it, and its icon. */
@Composable private fun ExtensionCards(state: AppState, store: AppStore, states: List<AppState>, room: PaddingValues, open: (ExtensionsPage) -> Unit) {
    val translate = translator()
    val away = state.outOfReach(appFormat()::day)
    val asks = away == null && LocalTabShown.current
    LaunchedEffect(asks) { if (asks) { store.refreshNetwork(); store.refreshPlugins(quiet = true) } }
    // A card of this computer says why it can't be reached, or nothing until it answered: a count of none may only mean it isn't known.
    fun ofComputer(line: ExtensionLine, known: Boolean) = when {
        away != null -> ExtensionLine(translate(away))
        known || state.plugins != null -> line
        else -> ExtensionLine("")
    }
    val browsers = remember(states) { states.filter { it.connection is LinkState.Ready }.flatMap { browserState(it.hello)?.open.orEmpty() } }
    val installed = state.plugins?.let { it.connectors.size + it.skills.size } ?: 0
    val cards = listOf(
        ExtensionsPage.Workflows to ofComputer(ExtensionLine.workflows(state.workflows, translate), known = state.workflows.isNotEmpty()),
        ExtensionsPage.Browser to ExtensionLine.browsers(browsers, translate),
        ExtensionsPage.Network to ofComputer(ExtensionLine.network(state.network, translate), known = state.network != null),
        ExtensionsPage.Marketplace to ofComputer(ExtensionLine.marketplace(installed, translate), known = installed > 0),
    )
    val measurer = rememberTextMeasurer()
    val scroll = rememberScrollState()
    ReturnsToStart { scroll.animateScrollTo(0) }
    BoxWithConstraints {
        // Four in a row, two, or one with a large text: as many as leave every name whole.
        val name = cards.maxOf { (page) -> measurer.measure(translate(page.title), Type.body.semibold).multiParagraph.minIntrinsicWidth }
        val fit = (maxWidth - Space.s16 * 2 + Space.s12) / (with(LocalDensity.current) { name.toDp() } + Space.s16 * 2 + Space.s12)
        val columns = if (fit >= 4) 4 else if (fit >= 2) 2 else 1
        Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = Space.s16)
            .padding(top = room.calculateTopPadding(), bottom = room.calculateBottomPadding()), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
            for (row in cards.chunked(columns)) Row(Modifier.fillMaxWidth().height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                for ((page, line) in row) ExtensionCard(page, line, Modifier.weight(1f).fillMaxHeight()) { open(page) }
            }
        }
    }
}

@Composable private fun ExtensionCard(page: ExtensionsPage, line: ExtensionLine, modifier: Modifier, open: () -> Unit) {
    val (source, pressed) = rememberPress()
    // The tab and a page say Extensions too, so flows find a card by its id.
    Column(modifier.semantics { testTagsAsResourceId = true }.testTag("card-${page.title.lowercase()}").heightIn(min = 132.dp)
        .pressScale(pressed).clip(RoundedRectangle(Radius.xl)).background(Palette.bubbleAgent)
        .clickable(source, null, role = Role.Button, onClick = open).padding(Space.s16), verticalArrangement = Arrangement.SpaceBetween) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                Text(tr(page.title), style = Type.body.semibold, color = Palette.text)
                Text(line.text, style = Type.footnote, color = if (line.needsYou) Palette.attention else Palette.secondary)
            }
            // The line says it too.
            if (line.needsYou) NotificationDotView(NotificationDot.NeedsYou, Modifier.clearAndSetSemantics {})
        }
        Symbol(page.icon, Modifier.padding(top = Space.s8), size = 28.dp, tint = Palette.text)
    }
}
