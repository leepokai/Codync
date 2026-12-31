package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentModels
import com.codync.android.core.Bot
import com.codync.android.core.Login
import com.codync.android.core.LoginSeat
import com.codync.android.core.ModelOption
import com.codync.android.core.ThreadSetup
import com.codync.android.core.chainModel
import com.codync.android.core.fill
import com.codync.android.core.headings
import com.codync.android.core.listValue
import com.codync.android.core.selected
import com.codync.android.core.settings
import com.codync.android.core.showsFast
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle

/** How many models show before "More models": an agent lists its newest first. */
private const val NEWEST = 6

/**
 * The model panel on a phone, as a sheet's body (iOS `ModelPanel`). At the top the agent in use (a menu of the agents'
 * logins, and adding a login profile to an agent that has them) and a search button. Then the agent's models, the newest
 * ones first and the rest under "More models", each with what it's for and a check on the one in use; a typed ID the
 * agent doesn't list is offered as a model ID, and a pull reads the list from the agent again. Under them one card holds
 * the model's effort (a slider) and its other settings and Fast mode (where [setFast] is given and the agent has it), the
 * bottom when the chat is summarized ([compaction], where given: [CompactionPicker]) and the
 * permission control (the [mode], where [setMode] is given: [ModeMenu]; Read only, no choice, for a plan thread: [readOnly]), then [notes];
 * with [locked] (the bot's own settings while a fallback runs) Fast mode, the summarizing and
 * the mode show as they are. In a conversation ([pickModel]) another login of the menu only shows its models, and what runs
 * changes once one of them is picked, since a change ends the agent's session (#1605). Picking a
 * model keeps the panel open, so its settings can follow; another model starts without settings. [bot] is nil for a
 * thread without one. [status] is its first row on a fallback or a thread's own pick ([ModelStatusRow]); [seatNote] says
 * how a resting login of the agent row rests. A bot's settings open it for each agent the bot runs on: a custom one's
 * [command] is typed on top, and a fallback is removed at the bottom ([remove]).
 */
@Composable internal fun ModelPanel(state: AppState, store: AppStore, backend: String, loginProfile: String?, model: String?,
    options: Map<String, String>, choose: (String?, Map<String, String>) -> Unit, fast: Boolean?, setFast: ((Boolean) -> Unit)?,
    bot: Bot?, seats: List<LoginSeat>,
    /** Takes a login picked in the menu at once (a settings form's). */
    pickSeat: (Login) -> Unit = {},
    /** A conversation's, instead of [pickSeat]: takes another login with the model picked on it. */
    pickModel: ((Login, ThreadSetup.Model) -> Unit)? = null, notes: List<Pair<String, Color>> = emptyList(),
    mode: String? = null, setMode: ((String) -> Unit)? = null, compaction: CompactionControl? = null,
    status: (@Composable () -> Unit)? = null,
    /** The running turn still works in [mode] while the picked one waits for the next. */
    waiting: WaitingMode? = null,
    seatNote: (Login) -> String? = { null }, readOnly: Boolean = false, locked: String? = null,
    /** The saved bot or thread bot whose permissions this panel changes; null for a plan thread, a fallback's own settings or a draft. */
    botId: String? = null, modifier: Modifier = Modifier, load: ModelLoad = store::agentModels,
    /** Logins listed but not to be picked now: their model list hasn't come, and their default model runs elsewhere. */
    unavailable: Set<Login> = emptySet(),
    /** Models not to be picked ("" the agent's default): the chain's other steps run them on this login. */
    taken: Set<String> = emptySet(),
    command: CommandField? = null, remove: (() -> Unit)? = null,
    /** What the place that opened the panel reads again after a pull: its own Permissions' list. */
    refreshed: suspend () -> Unit = {}) {
    val running = Login(backend, loginProfile)
    // The login whose models show instead of the running one's ([pickModel]).
    var looked by remember { mutableStateOf<Login?>(null) }
    val browsed = looked?.takeIf { it != running }
    val current = browsed ?: running
    ReportLeft(browsed != null)
    // A plan thread reads permissions as Read only and a fallback only shows its settings: neither asks for bot-only modes.
    val scopedBotId = botId?.takeIf { setMode != null && !readOnly && locked == null && browsed == null }
    val models = rememberModelCatalog(state, load, current.backend, current.loginProfile, scopedBotId)
    val catalog = models.catalog
    var query by remember { mutableStateOf("") }
    var searching by remember { mutableStateOf(false) }
    var showsOlder by remember { mutableStateOf(false) }
    // The model in use as the list has it: "" for Default; none of a browsed login's is.
    val value = if (browsed == null) catalog.listValue(model) else null
    val choices = (catalog ?: AgentModels(emptyList())).options(model.takeIf { browsed == null }, translator())
    val typed = query.trim()
    val found = if (typed.isEmpty()) choices else choices.filter { it.matches(typed) }
    // What's typed, offered as a model ID when nothing listed has it.
    val custom = typed.takeUnless { t -> t.isEmpty() || choices.any { it.id == t || it.label == t } }
    // The models under "More models"; none while searching.
    val older = if (typed.isEmpty()) found.drop(NEWEST) else emptyList()
    val shown = if (typed.isEmpty() && !showsOlder) found.take(NEWEST) else found
    val headings = shown.headings()
    val listed = !catalog?.models.isNullOrEmpty()
    // Why reading the list failed (the list kept before stays above it), or why it shows nothing (more).
    val empty = if (models.loading) null else models.failure
        ?: if (custom != null || (listed && found.isNotEmpty())) null
        else if (listed) "No results" else "This agent doesn't advertise a model list. Leave Default or enter a model ID."
    // While locked, the bot's own agent's list: Fast mode and the mode are that agent's, not the fallback's.
    val ownModes = if (locked == null || bot == null) null else state.modelLists[modelListKey(bot.backend, bot.loginProfile)]
    val showsFast = setFast != null && if (locked != null && bot != null) ownModes.showsFast(bot.backend, fast == true, bot)
        else catalog.showsFast(backend, fast == true, bot)
    // A pick ends the search's typing: the keyboard goes, so Back then closes the panel instead of only the keyboard.
    val keyboard = LocalSoftwareKeyboardController.current
    fun isTaken(id: String) = id != value && chainModel(id).orEmpty() in taken
    fun pick(id: String) {
        keyboard?.hide()
        if (id == value || isTaken(id)) return
        val picked = id.ifEmpty { null }
        if (browsed == null || pickModel == null) return choose(picked, emptyMap())
        // The model it runs, on another login of its agent, keeps its settings.
        val keeps = browsed.backend == backend && catalog.listValue(model) == id
        pickModel(browsed, ThreadSetup.Model.of(picked, if (keeps) options else emptyMap()))
        looked = null
        Analytics.capture(AnalyticsEvent.AgentBrowsed(AgentBrowse.Picked))
    }
    fun browse(login: Login) {
        if (pickModel == null) return pickSeat(login)
        looked = login; query = ""; showsOlder = false
    }
    // The one in use is never folded away.
    LaunchedEffect(catalog == null) { if (found.drop(NEWEST).any { it.id == value }) showsOlder = true }

    Column(modifier.fillMaxSize()) {
        status?.invoke()
        waiting?.let { ModeWaitsRow(state, it, models.modeCatalog) }
        PanelTop(state, store, current, seats, unavailable, ::browse, seatNote, loadingFirst = models.loading && catalog == null,
            searching = searching) { searching = !searching; if (!searching) query = "" }
        AnimatedVisibility(searching, enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
            SearchField(query, { query = it }, Modifier.padding(start = Space.s16, end = Space.s16, bottom = Space.s8), prompt = "Search or enter a model ID",
                autoFocus = true)
        }
        if (!searching && backend == "custom" && command != null) Box(Modifier.padding(horizontal = Space.s16, vertical = Space.s8)) {
            FieldBox(command.command, { command.set(it.ifEmpty { null }) }, "ACP command, e.g. my-agent --acp", style = Type.callout.monospaced,
                fill = Palette.surface, capitalize = false)
        }
        // Pull down: the computer reads the list from the agent again; the indicator stays until it has.
        PullToRefresh({ models.refresh(); refreshed() }, Modifier.weight(1f)) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = Space.s8, end = Space.s8, bottom = Space.s8),
                verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                items(shown, key = { it.id.orEmpty() }) { choice ->
                    val id = choice.id.orEmpty()
                    Column {
                        headings[choice.id]?.let { ProviderHeading(it, Modifier.padding(horizontal = Space.s12)) }
                        ModelRow(choice.name, catalog?.models?.firstOrNull { it.id == id }?.description, on = id == value, taken = isTaken(id)) { pick(id) }
                    }
                }
                if (older.isNotEmpty()) item {
                    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable(role = Role.Button) { showsOlder = !showsOlder }
                        .padding(horizontal = Space.s12), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                        Text(if (showsOlder) tr("Fewer models") else tr("More models (%d)").format(older.size), style = Type.subheadline,
                            color = Palette.secondary)
                        Symbol(if (showsOlder) "chevron.up" else "chevron.down", size = 10.dp, tint = Palette.secondary)
                    }
                }
                if (custom != null) item {
                    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable(enabled = !isTaken(custom), role = Role.Button) { pick(custom); query = "" }
                        .padding(horizontal = Space.s12), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                        Symbol("plus", size = 12.dp, tint = Palette.secondary)
                        Text(custom, Modifier.weight(1f, fill = false), style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Spacer(Modifier.weight(1f))
                        Text(tr(if (isTaken(custom)) "Already in this list" else "Model ID"), style = Type.caption, color = Palette.tertiary)
                    }
                }
                if (empty != null) item { Text(tr(empty), Modifier.padding(Space.s12), style = Type.caption, color = Palette.tertiary) }
            }
        }
        // While searching, the list gets the room the keyboard leaves.
        if (!searching && browsed != null) Text(fill(tr("Pick a model to switch to {name}."), "name" to (seats.firstOrNull { it.login == browsed }?.name ?: browsed.backend)),
            Modifier.fillMaxWidth().padding(horizontal = Space.s20, vertical = Space.s12), style = Type.subheadline, color = Palette.secondary)
        else if (!searching) SettingsCard(catalog, models.modeCatalog, model, options, { choose(model, it) }, mode, setMode, if (showsFast) setFast else null,
            fast == true, bot?.fastModeRefusal(translator()), compaction, readOnly,
            locked, waiting?.waits?.name)
        if (!searching && notes.isNotEmpty()) Column(Modifier.fillMaxWidth().padding(start = Space.s20, end = Space.s20, bottom = Space.s12),
            verticalArrangement = Arrangement.spacedBy(Space.s6)) {
            for ((text, tone) in notes) Text(text, style = Type.caption, color = tone)
        }
        if (!searching && remove != null) RemoveFallback(remove)
    }
}

/** Counts a login's models looked at ([browsing]) when the panel closes on them, nothing picked. */
@Composable private fun ReportLeft(browsing: Boolean) {
    val left by rememberUpdatedState(browsing)
    DisposableEffect(Unit) { onDispose { if (left) Analytics.capture(AnalyticsEvent.AgentBrowsed(AgentBrowse.Left)) } }
}

/** Remove fallback, well under the settings card, so a finger off the effort's track never lands on it. */
@Composable private fun ColumnScope.RemoveFallback(remove: () -> Unit) {
    Box(Modifier.padding(top = Space.s14, bottom = Space.s8).align(Alignment.CenterHorizontally).heightIn(min = 48.dp).clip(Capsule())
        .plainButton(action = remove).semantics { testTagsAsResourceId = true }.testTag("remove-fallback").padding(horizontal = Space.s24),
        contentAlignment = Alignment.Center) {
        Text(tr("Remove fallback"), style = Type.body, color = Palette.danger)
    }
}

/** The provider ([name]) of the models under it, in a list of an agent that has several. */
@Composable private fun ProviderHeading(name: String, modifier: Modifier) =
    Text(name, modifier.fillMaxWidth().padding(top = Space.s10, bottom = Space.s2).semantics { heading() }, style = Type.caption, color = Palette.tertiary,
        maxLines = 1, overflow = TextOverflow.Ellipsis)

/** The agent in use ([current]), a menu of the agents' logins (a resting one with when it resets or why it can't answer, [seatNote];
 *  one that is [unavailable] says why) and "Add login profile"; then a spinner while the first list loads, and search. */
@Composable private fun PanelTop(state: AppState, store: AppStore, current: Login, seats: List<LoginSeat>, unavailable: Set<Login>, pickSeat: (Login) -> Unit,
    seatNote: (Login) -> String?, loadingFirst: Boolean, searching: Boolean, toggleSearch: () -> Unit) {
    val backend = current.backend
    var adding by remember { mutableStateOf(false) }
    val addsLogin = agentBackends(state).firstOrNull { it.id == backend && it.loginProfiles != null }
    Row(Modifier.fillMaxWidth().padding(start = Space.s16, end = Space.s16, top = Space.s16, bottom = Space.s8), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
        // The chip takes what the row has left and ellipsizes, so a long name ("Claude Code (not installed) · …") never
        // squeezes Search out of the row.
        val unknown = tr("Model list not loaded")
        Box(Modifier.weight(1f)) { DropdownMenu({
            // The login under the agent's name, as in iOS's menu: a long one (an email) wraps badly beside it.
            seats.map { seat ->
                val off = seat.login in unavailable
                MenuItem(seat.agent, selected = seat.login == current, verbatim = true, enabled = !off,
                    detail = listOfNotNull(seat.account, if (off) unknown else seatNote(seat.login)).joinToString(" · ").ifEmpty { null }) { if (seat.login != current) pickSeat(seat.login) }
            } +
                listOfNotNull(addsLogin?.let { MenuItem("Add login profile", icon = "plus", divider = true) { adding = true } })
        }, Modifier.clip(Capsule()), label = "Agent") {
            ChipLabel {
                AgentIcon(agentRegistry(state, backend), 18.dp)
                Text(seats.firstOrNull { it.login == current }?.name ?: backend, style = Type.subheadline, color = Palette.secondary, maxLines = 1,
                    overflow = TextOverflow.Ellipsis)
            }
        } }
        val loading = tr("Loading available models")
        if (loadingFirst) Spinner(14.dp, Modifier.semantics { contentDescription = loading })
        IconButton(if (searching) "Close search" else "Search models", if (searching) "xmark" else "magnifyingglass", action = toggleSearch)
    }
    if (addsLogin != null) CodyncSheet(adding, { adding = false }) { AgentSheet(addsLogin, state, store, opensLogins = true, startLogin = current.loginProfile.orEmpty()) }
}

/** A model: its [name] and what it's for ([about]), checked and filled when it's the one in use ([on]); one [taken] by
 *  another step of the chain can't be picked, and says so. */
@Composable private fun ModelRow(name: String, about: String?, on: Boolean, taken: Boolean, pick: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clip(RoundedRectangle(Radius.m))
        .background(if (on) Palette.bubbleAgent else Color.Transparent).clickable(enabled = !taken, role = Role.Button, onClick = pick)
        .semantics { this.selected = on }.padding(horizontal = Space.s12, vertical = Space.s10),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(name, style = Type.body, color = if (taken) Palette.secondary else Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (!about.isNullOrEmpty()) Text(about, style = Type.footnote, color = Palette.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (taken) Text(tr("Already in this list"), style = Type.caption, color = Palette.tertiary)
        else Symbol("checkmark", Modifier.alpha(if (on) 1f else 0f), size = 14.dp, tint = Palette.text)
    }
}

/**
 * The model's effort as a slider and its other settings as menus ([setOptions] takes them all), then Fast mode (when
 * [setFast] is given; [refusal]: why the agent turned it down), then at the bottom ([PanelMenus]) when the chat is
 * summarized ([compaction], middle) and the permission control (right, when [setMode] is given): one card, none when
 * there's nothing to set.
 */
@Composable private fun SettingsCard(catalog: AgentModels?, modeCatalog: AgentModels?, model: String?, options: Map<String, String>, setOptions: (Map<String, String>) -> Unit,
    mode: String?, setMode: ((String) -> Unit)?, setFast: ((Boolean) -> Unit)?, fast: Boolean, refusal: String?,
    compaction: CompactionControl?, readOnly: Boolean, locked: String?, modeName: String?) {
    val settings: List<ModelOption> = catalog.settings(model)
    val error = catalog.selected(model)?.optionsError
    if (settings.isEmpty() && error == null && setMode == null && compaction == null && setFast == null && !readOnly) return
    Column(Modifier.padding(start = Space.s12, end = Space.s12, bottom = Space.s10).fillMaxWidth().clip(RoundedRectangle(Radius.l)).background(Palette.surface)
        .padding(Space.s14), verticalArrangement = Arrangement.spacedBy(Space.s12)) {
        for (option in settings) {
            if (option.isReasoning) {
                ReasoningSlider(option, options[option.id]) { level ->
                    setOptions(if (level == null) options - option.id else options + (option.id to level))
                }
            } else SettingLine(option.name) {
                ChoicePicker(options[option.id] ?: option.default.orEmpty(), option.values.map { it.id to it.name },
                    { setOptions(options + (option.id to it)) }, label = option.name)
            }
        }
        error?.let { Text(tr(it), style = Type.caption, color = Palette.warning) }
        if (setFast != null && locked != null) {
            Row(Modifier.fillMaxWidth().heightIn(min = 32.dp).semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                Symbol("bolt", size = 14.dp, tint = Palette.secondary)
                Text(tr("Fast mode"), Modifier.weight(1f), style = Type.subheadline, color = Palette.secondary)
                Text(tr(if (fast) "Fast" else "Standard"), style = Type.subheadline, color = Palette.secondary)
            }
        } else if (setFast != null) {
            CodyncSwitch(fast, setFast, Modifier.fillMaxWidth().heightIn(min = 32.dp)) {
                Symbol("bolt", size = 14.dp, tint = Palette.secondary)
                Text(tr("Fast mode"), style = Type.subheadline, color = Palette.secondary)
            }
            refusal?.let { Text(tr(it), style = Type.caption, color = Palette.secondary) }
        }
        PanelMenus(compaction, mode, modeCatalog, setMode, readOnly, locked, modeName)
    }
}
