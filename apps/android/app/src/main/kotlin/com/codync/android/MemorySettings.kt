package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.design.*
import kotlinx.serialization.json.JsonPrimitive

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

/** How dreaming runs (iOS `DreamSettings`): its model (Auto, then the agent's own), the quiet time before a run and the
 * messages it reads. */
internal fun CardRows.dreamSettings(bot: Bot, state: AppState, store: AppStore) {
    if (bot.codyncMemory == false) {
        row { MutedNote(tr("Dreaming is off while Codync's memory is off.")) }
        return
    }
    row {
        val models = rememberModelCatalog(state, store::agentModels, bot.backend, bot.loginProfile)
        val catalog = models.catalog
        val listed = catalog?.models.orEmpty().filter { it.id != catalog?.agentDefault?.id }
        val options = listOf("" to "Auto") + listed.map { it.id to it.name } +
            listOfNotNull(bot.dreamModel?.takeIf { chosen -> listed.none { it.id == chosen } }?.let { it to it })
        SettingRow("Model") { ChoicePicker(bot.dreamModel ?: "", options, { store.setMemorySetting(bot, "dreamModel", JsonPrimitive(it)) }) }
    }
    row {
        SettingRow("Runs after quiet time") {
            ChoicePicker(bot.dreamIdleMinutes ?: DEFAULT_IDLE, DREAM_IDLE.map { it to tr("{count} min").replace("{count}", "$it") },
                { store.setMemorySetting(bot, "dreamIdleMinutes", JsonPrimitive(it)) })
        }
    }
    row {
        SettingRow("Messages a run") {
            ChoicePicker(bot.dreamBatch ?: DEFAULT_BATCH, DREAM_BATCH.map { it to "$it" }, { store.setMemorySetting(bot, "dreamBatch", JsonPrimitive(it)) })
        }
    }
}

@Composable private fun SettingRow(title: String, picker: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(tr(title), Modifier.weight(1f), style = Type.body, color = Palette.text)
        picker()
    }
}

@Composable private fun MutedNote(text: String) = Text(text, style = Type.footnote, color = Palette.secondary)
