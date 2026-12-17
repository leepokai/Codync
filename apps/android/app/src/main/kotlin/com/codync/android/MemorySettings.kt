package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.AgentBackend
import com.codync.android.core.AgentModels
import com.codync.android.core.Bot
import com.codync.android.core.Fallback
import com.codync.android.core.Login
import com.codync.android.core.WireJson
import com.codync.android.design.*
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.encodeToJsonElement

/** Dreaming's quiet minutes and messages a run on offer, the host's defaults (20, 15) among them (iOS `DreamSettings`). */
private val DREAM_IDLE = listOf(5, 10, 20, 30, 60)
private val DREAM_BATCH = listOf(5, 10, 15, 25, 40)
private const val DEFAULT_IDLE = 20
private const val DEFAULT_BATCH = 15

/** Remembering the person, first in About you (iOS `MemoryPersonSwitch`): this bot's own switch, for whichever memory it
 * keeps; its line says it's this bot's, as the facts under it are shared by every bot, and what the host makes of it
 * (`rememberingPerson`: a bot that doesn't use what the bots share keeps only the work). */
internal fun CardRows.memoryPersonSwitch(bot: Bot, store: AppStore) {
    val remembers = bot.remembersPerson
    row {
        CodyncSwitch(bot.rememberPerson ?: true, { store.setMemorySetting(bot, "rememberPerson", JsonPrimitive(it)) }, Modifier.fillMaxWidth()) {
            Text(tr("Remember things about you"), style = Type.body, color = Palette.text)
        }
    }
    row {
        MutedNote(tr(if (remembers) "This bot keeps what you tell it about yourself."
            else "Off: this bot remembers only the work, nothing about you as a person."))
    }
}

/** Codync's own memory beside the harness's, only where that is on (iOS `CodyncMemorySwitch`); [turnOn] asks first, as
 * both memories would then be on. */
internal fun CardRows.codyncMemorySwitch(bot: Bot, harness: String, store: AppStore, turnOn: () -> Unit) {
    if (bot.harnessMemory != true) return
    val on = bot.codyncMemory ?: true
    row {
        CodyncSwitch(on, { if (it) turnOn() else store.setMemorySetting(bot, "codyncMemory", JsonPrimitive(false)) }, Modifier.fillMaxWidth()) {
            Text(tr("Codync's memory"), style = Type.body, color = Palette.text)
        }
    }
    row {
        MutedNote(tr(if (on) "Both memories are on: things may be remembered twice, and edits here don't reach {name}'s own memory."
            else "Off: {name}'s own memory is this bot's memory. What Codync kept stays here.").replace("{name}", harness))
    }
}

/** How dreaming runs (iOS `DreamSettings`): on the bot's agent (its model by a rule) or on one the user picked, the quiet
 * time before a run and the messages it reads. */
internal fun CardRows.dreamSettings(bot: Bot, state: AppState, store: AppStore) {
    if (bot.codyncMemory == false) {
        row { MutedNote(tr("Dreaming is off while Codync's memory is off.")) }
        return
    }
    val backends = agentBackends(state)
    // Dreaming on a login, starting on its agent's cheapest model.
    val picked = { login: Login -> Fallback(login.backend, model = backends.firstOrNull { it.id == login.backend }?.cheapest, loginProfile = login.loginProfile) }
    val fix = { step: Fallback? -> store.setMemorySetting(bot, "dreamAgent", step?.let { WireJson.encodeToJsonElement(it) } ?: JsonNull) }
    val fixed = bot.dreamAgent
    row {
        SettingRow("Agent") {
            ChoicePicker(fixed != null, listOf(false to tr("Same as this bot"), true to tr("Pick one")), select = { pick ->
                // The bot's own agent and login, else (a custom command, which the app can't pick) the first one here.
                val start = backends.firstOrNull { it.id == bot.backend }?.let { Login(it.id, bot.loginProfile) }
                    ?: backends.firstOrNull { it.available }?.let { Login(it.id) }
                fix(if (pick) start?.let(picked) else null)
            })
        }
    }
    if (fixed != null) {
        row {
            AgentStepRow("Dreaming's agent", state, store, fixed, bot, { fix(it) }) { login ->
                fix(if (login.backend == fixed.backend) fixed.copy(loginProfile = login.loginProfile) else picked(login))
            }
        }
    } else {
        row {
            val catalog = rememberModelCatalog(state, store::agentModels, bot.backend, bot.loginProfile).catalog
            val rules = listOf("same" to tr("Same as the bot"), "cheapest" to cheapestLabel(backends.firstOrNull { it.id == bot.backend }, catalog),
                "perAgent" to tr("Per agent"))
            SettingRow("Model") {
                ChoicePicker(bot.dreamModelRule ?: "cheapest", rules, select = { store.setMemorySetting(bot, "dreamModelRule", JsonPrimitive(it)) })
            }
        }
        if (bot.dreamModelRule == "perAgent") {
            val available = backends.filter { it.available }
            for (backend in available.filter { it.id == bot.backend } + available.filter { it.id != bot.backend }) {
                row { PerAgentModelRow(bot, backend, state, store) }
            }
        }
    }
    row {
        SettingRow("Runs after quiet time") {
            ChoicePicker(bot.dreamIdleMinutes ?: DEFAULT_IDLE, DREAM_IDLE.map { it to tr("{count} min").replace("{count}", "$it") },
                select = { store.setMemorySetting(bot, "dreamIdleMinutes", JsonPrimitive(it)) })
        }
    }
    row {
        SettingRow("Messages a run") {
            ChoicePicker(bot.dreamBatch ?: DEFAULT_BATCH, DREAM_BATCH.map { it to "$it" },
                select = { store.setMemorySetting(bot, "dreamBatch", JsonPrimitive(it)) })
        }
    }
}

/** The Cheapest choice for agent [backend]: the model it runs on, by its name where the agent's list has it. */
@Composable private fun cheapestLabel(backend: AgentBackend?, catalog: AgentModels?): String {
    val id = backend?.cheapest ?: return tr("Cheapest · uses the bot's model")
    return tr("Cheapest · {name}").replace("{name}", catalog?.models?.firstOrNull { it.id == id }?.name ?: id)
}

/** Per agent: the model dreaming runs on while the bot is on [backend], Cheapest (none named) first. */
@Composable private fun PerAgentModelRow(bot: Bot, backend: AgentBackend, state: AppState, store: AppStore) {
    val catalog = rememberModelCatalog(state, store::agentModels, backend.id, null).catalog
    val listed = catalog?.models.orEmpty().filter { it.id != catalog?.agentDefault?.id }
    val chosen = bot.dreamModels?.get(backend.id)
    val options = listOf("" to cheapestLabel(backend, catalog)) + listed.map { it.id to it.name } +
        listOfNotNull(chosen?.takeIf { c -> listed.none { it.id == c } }?.let { it to it })
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        AgentIcon(agentRegistry(state, backend.id), 18.dp)
        Text(backend.name, style = Type.body, color = Palette.text)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            ChoicePicker(chosen ?: "", options, { id ->
                val map = bot.dreamModels.orEmpty().toMutableMap().apply { if (id.isEmpty()) remove(backend.id) else put(backend.id, id) }
                store.setMemorySetting(bot, "dreamModels", JsonObject(map.mapValues { JsonPrimitive(it.value) }))
            })
        }
    }
}

@Composable private fun SettingRow(title: String, picker: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(tr(title), style = Type.body, color = Palette.text)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { picker() }
    }
}

@Composable private fun MutedNote(text: String) = Text(text, style = Type.footnote, color = Palette.secondary)
