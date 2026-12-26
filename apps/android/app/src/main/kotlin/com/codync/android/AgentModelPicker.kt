package com.codync.android

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.AgentModels
import com.codync.android.core.Bot
import com.codync.android.core.chainModel
import com.codync.android.core.Login
import com.codync.android.core.ModeChoice
import com.codync.android.core.LoginSeat
import com.codync.android.core.headings
import com.codync.android.core.listValue
import com.codync.android.core.loginSeats
import com.codync.android.core.selected
import com.codync.android.core.settings
import com.codync.android.core.showsFast
import com.codync.android.design.*
import com.kyant.shapes.Capsule

private enum class PickerStage { Closed, Agents, Models, Settings }

/** A row of the agent or model list (iOS `AgentModelPicker.Choice`); [suggested] labels it Suggested, [heading] is the provider
 *  named above it. */
private class Choice(val name: String, val on: Boolean, val suggested: Boolean = false, val note: String? = null, val heading: String? = null, val pick: () -> Unit)

/** Why a fallback editor suggests another login of the bot's own agent (its ⓘ). */
internal const val ABOUT_SUGGESTED = "Another login of the same agent picks up the same session, so nothing of the conversation is lost."

/**
 * Models come from the selected computer's agent, never a bundled list (iOS `AgentModelPicker`).
 * The selected model's settings follow it; Fast mode is its own row while the agent offers it, and the permission control
 * ([ModeMenu], the bot's [mode]) sits at the bottom right where [setMode] is given, with when the chat is summarized
 * ([compaction]) in the middle of that row ([PanelMenus]). Without [setFast] (a fallback's model),
 * the bot's own session and Fast mode don't apply, so neither shows. The agent is picked as one of its
 * logins ([agents]); with [store], the list ends on "Add login profile…" for an agent that has login profiles. The
 * [suggested] logins (a fallback's: the bot's own agent's other ones) come first, labelled Suggested, with an ⓘ saying why.
 */
@Composable internal fun AgentModelPicker(state: AppState, load: ModelLoad, backend: String, selection: String?,
    options: Map<String, String>, fastMode: Boolean, bot: Bot?, choose: (String?, Map<String, String>) -> Unit, setFast: ((Boolean) -> Unit)?,
    agents: List<LoginSeat> = emptyList(), chooseAgent: ((Login) -> Unit)? = null,
    mode: String? = null, setMode: ((String) -> Unit)? = null, compaction: CompactionControl? = null, expanded: Boolean = false, loginProfile: String? = null, store: AppStore? = null, suggested: List<Login> = emptyList(),
    /** The saved bot whose permission modes this picker changes; its scoped list never feeds models or Fast mode. */
    botId: String? = null,
    /** Logins listed but not to be picked now: their model list hasn't come, and their default model runs elsewhere. */
    unavailable: Set<Login> = emptySet(),
    /** Models not to be picked ("" the agent's default): the chain's other steps run them on this login. */
    taken: Set<String> = emptySet(),
    /** Whether the chat runs on this step now: "In use", at the end of the summary or, where that would leave the names no room, under it. */
    inUse: Boolean = false,
    agentDetails: @Composable () -> Unit = {}) {
    val models = rememberModelCatalog(state, load, backend, loginProfile, botId)
    val catalog = models.catalog
    // expanded: a fallback just added starts open on its choices.
    var stage by remember { mutableStateOf(if (expanded) PickerStage.Settings else PickerStage.Closed) }
    var query by remember { mutableStateOf("") }
    var adding by remember { mutableStateOf(false) }
    var aboutSuggested by remember { mutableStateOf(false) }
    val current = Login(backend, loginProfile)
    val addsLogin = store?.let { agentBackends(state).firstOrNull { it.id == backend }?.takeIf { it.loginProfiles != null } }
    fun open(next: PickerStage) { query = ""; stage = next }
    // The agent's own "Default" entry is the same choice as no model.
    val value = catalog.listValue(selection)
    val selectedModel = catalog.selected(selection)
    val modelOptions = catalog.settings(selection)
    val modelChoices = (catalog ?: AgentModels(emptyList())).options(selection, translator())
    val agentName = agents.firstOrNull { it.login == current }?.name ?: backend
    val modelName = if (value.isEmpty()) tr("Default") else modelChoices.firstOrNull { it.id == value }?.label ?: value
    // The effort names the level in use, as its row does.
    val levels = modelOptions.mapNotNull { option ->
        if (option.isReasoning) option.values.getOrNull(option.restingLevel(options[option.id]))?.name
        else option.values.firstOrNull { it.id == (options[option.id] ?: option.default) }?.name
    }.map { tr(it) }
    val permissions = setMode?.let { ModeChoice.choices(mode, models.modeCatalog).second.shownLabel() }
    val summary = (listOf(agentName, modelName) + levels + listOfNotNull(tr("Fast").takeIf { fastMode }, permissions)).joinToString(" · ")
    val unfold = tr(if (stage == PickerStage.Closed) "Collapsed" else "Expanded")
    Column(Modifier.fillMaxWidth().animateContentSize(Motion.layoutSize), verticalArrangement = Arrangement.spacedBy(Space.s8)) {
        Row(Modifier.fillMaxWidth().clickable { open(if (stage == PickerStage.Closed) PickerStage.Models else PickerStage.Closed) }
            .semantics { stateDescription = unfold }.padding(vertical = Space.s8),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
            WordsRow(Modifier.weight(1f), gap = Space.s8, words = {
                Crossfade(summary, animationSpec = Motion.fade(), label = "Agent summary") { text -> Text(text, style = Type.subheadline, color = Palette.text) }
            }) {
                if (inUse) Text(tr("In use"), Modifier.clip(Capsule()).background(Palette.accentFill).padding(horizontal = Space.s8, vertical = Space.s2),
                    style = Type.caption.medium, color = Palette.onAccent)
            }
            Symbol(if (stage == PickerStage.Closed) "chevron.down" else "chevron.up", size = 12.dp, tint = Palette.secondary)
        }
        if (stage != PickerStage.Closed) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s8)) {
                if (chooseAgent != null) LinkButton(agentName, Modifier.weight(1f)) { open(if (stage == PickerStage.Agents) PickerStage.Settings else PickerStage.Agents) }
                LinkButton(modelName, Modifier.weight(1f)) { open(if (stage == PickerStage.Models) PickerStage.Settings else PickerStage.Models) }
            }
            agentDetails()
            if (stage == PickerStage.Agents || stage == PickerStage.Models) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s6)) {
                    if (stage == PickerStage.Models && chooseAgent != null) IconButton("Back", "chevron.left") { open(PickerStage.Agents) }
                    Box(Modifier.weight(1f)) { PlainTextField(query, { query = it }, prompt = if (stage == PickerStage.Agents) "Search agents" else "Search models", singleLine = true) }
                    if (stage == PickerStage.Agents && agents.any { it.login in suggested }) IconButton("Why another login?", "info.circle") { aboutSuggested = true }
                    if (models.loading) Spinner(12.dp) else IconButton(if (models.failure == null) "Refresh model list" else "Retry model list", "arrow.clockwise") { models.retry++ }
                }
                val choices = if (stage == PickerStage.Agents) agents.sortedByDescending { it.login in suggested }.map { seat ->
                    Choice(seat.name, seat.login == current, suggested = seat.login in suggested, note = "Model list not loaded".takeIf { seat.login in unavailable }) {
                        if (seat.login != current) chooseAgent?.invoke(seat.login); open(PickerStage.Models)
                    }
                }.filter { it.name.contains(query, ignoreCase = true) } else modelChoices.filter { it.matches(query) }.let { found ->
                    val headings = found.headings()
                    found.map { model ->
                        val id = model.id.orEmpty()
                        Choice(model.name, id == value, note = "Already in this list".takeIf { id != value && id in taken }, heading = headings[model.id]) { if (id != value) choose(id.ifEmpty { null }, emptyMap()); open(PickerStage.Settings) }
                    }
                }
                val scroll = rememberScrollState()
                // The rows blur under the edges into the card's fill (an outlined card has none: the page shows).
                val ground = if (LocalCardStyle.current == CardStyle.Outlined) Palette.background else Palette.surface
                ScrollEdges(scroll, Modifier.heightIn(max = 180.dp), ground) { Column(Modifier.verticalScroll(scroll)) {
                    for (choice in choices) {
                        choice.heading?.let { ProviderHeading(it, Modifier.padding(horizontal = Space.s6)) }
                        Row(Modifier.fillMaxWidth().clickable(enabled = choice.note == null, onClick = choice.pick)
                            .padding(horizontal = Space.s6, vertical = Space.s10), verticalAlignment = Alignment.CenterVertically) {
                            Text(choice.name, Modifier.weight(1f), style = Type.body, color = if (choice.note == null) Palette.text else Palette.secondary)
                            choice.note?.let { Text(tr(it), Modifier.padding(end = Space.s6), style = Type.caption, color = Palette.secondary) }
                            if (choice.suggested) Text(tr("Suggested"), Modifier.padding(end = Space.s6), style = Type.caption, color = Palette.secondary)
                            if (choice.on) Symbol("checkmark", size = 12.dp, tint = Palette.text)
                        }
                    }
                    if (choices.isEmpty()) Text(tr("No results"), style = Type.caption, color = Palette.secondary)
                    if (stage == PickerStage.Agents && addsLogin != null) Row(Modifier.fillMaxWidth().clickable { adding = true }
                        .padding(horizontal = Space.s6, vertical = Space.s10), verticalAlignment = Alignment.CenterVertically) {
                        Text(tr("Add login profile…"), Modifier.weight(1f), style = Type.body, color = Palette.secondary)
                        Symbol("plus", size = 12.dp, tint = Palette.secondary)
                    }
                } }
                if (stage == PickerStage.Models && (backend == "custom" || (!models.loading && catalog?.models.isNullOrEmpty()))) {
                    var typed by remember(backend, loginProfile, value) { mutableStateOf(value) }
                    val currentKey = chainModel(value).orEmpty()
                    val typedKey = chainModel(typed).orEmpty()
                    val blocked = typedKey != currentKey && typedKey in taken
                    PlainTextField(typed, { next ->
                        typed = next
                        val key = chainModel(next).orEmpty()
                        if (key == currentKey || key !in taken) choose(next.ifEmpty { null }, emptyMap())
                    }, prompt = "Default", singleLine = true)
                    if (blocked) Text(tr("Already in this list"), style = Type.caption, color = Palette.secondary)
                }
            }
            for (option in modelOptions) {
                if (option.isReasoning) {
                    ReasoningSlider(option, options[option.id]) { level ->
                        choose(selection, if (level == null) options - option.id else options + (option.id to level))
                    }
                } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(tr(option.name), Modifier.weight(1f), style = Type.caption, color = Palette.secondary)
                    val fallback = option.values.firstOrNull { it.id == option.default }?.let { tr(it.name) }
                    LinkButton(tr("Default") + (fallback?.let { " · $it" } ?: "") + if (options[option.id] == null) " ✓" else "",
                        style = Type.caption) { choose(selection, options - option.id) }
                }
                if (option.values.isNotEmpty()) Row(Modifier.horizontalScroll(rememberScrollState())) {
                    SegmentedChoice(options[option.id] ?: option.default.orEmpty(), option.values.map { it.id to it.name },
                        { choose(selection, options + (option.id to it)) }, Modifier.width((option.values.size * 75).dp))
                }
            }
            }
            selectedModel?.optionsError?.let { Text(tr(it), style = Type.caption, color = Palette.warning) }
            models.failure?.let { Text(tr(it), style = Type.caption, color = Palette.warning) }
            if (setFast != null && catalog.showsFast(backend, fastMode, bot)) SwitchRow("Fast mode", bot?.fastModeRefusal(translator()).orEmpty(), fastMode, setFast)
            PanelMenus(compaction, mode, models.modeCatalog, setMode)
            if (setFast != null) Text(tr("Changing the model starts a new agent session. Chat history is kept."), style = Type.caption, color = Palette.secondary)
        }
    }
    if (store != null && addsLogin != null) CodyncSheet(adding, { adding = false }) { AgentSheet(addsLogin, state, store, opensLogins = true, startLogin = loginProfile.orEmpty()) }
    NoticeDialog("Another login", aboutSuggested, { aboutSuggested = false }, ABOUT_SUGGESTED)
}

/** The provider ([name]) of the models under it, in a list of an agent that has several. */
@Composable internal fun ProviderHeading(name: String, modifier: Modifier = Modifier) =
    Text(name, modifier.fillMaxWidth().padding(top = Space.s10, bottom = Space.s2).semantics { heading() }, style = Type.caption, color = Palette.tertiary,
        maxLines = 1, overflow = TextOverflow.Ellipsis)

/** [agents] as the Agent pickers list them, one row per login (an agent that can't run says why: [AgentBackend.pickerName]), in the app's language. */
@Composable internal fun pickerSeats(agents: List<AgentBackend>, on: Login, logins: ((AgentBackend) -> List<String?>?)? = null): List<LoginSeat> =
    agents.map { if (it.available) it else it.copy(name = tr(it.pickerName)) }.loginSeats(on, tr("Default login profile"), tr("New login profile"), logins)

/** The logins a chat's box can switch to (iOS `BotStore.readySeats`, the desktop's `readySeats`): the installed agents and the one [on]. */
@Composable internal fun readySeats(state: AppState, on: Login): List<LoginSeat> =
    pickerSeats(agentBackends(state).filter { it.available || it.id == on.backend }, on)

