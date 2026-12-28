package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.codync.android.design.CardSection
import com.codync.android.design.ChoicePicker
import com.codync.android.design.ValueRow

@Composable
internal fun AppearanceSettings() {
    val mode by AppearancePreferences.mode.collectAsStateWithLifecycle()
    val agentLogos by AppearancePreferences.agentLogos.collectAsStateWithLifecycle()
    val portrait by AppearancePreferences.agentPortrait.collectAsStateWithLifecycle()
    CardSection("Appearance", "Only changes appearance on this device.") {
        row {
            ValueRow("Theme") {
                ChoicePicker(mode, Appearance.entries.map { it to it.label }, AppearancePreferences::select, label = "Theme")
            }
        }
        row {
            SwitchRow("Show agent logos", "Marks each bot with its agent's logo when your bots use more than one agent.",
                isOn = agentLogos, onChange = AppearancePreferences::showAgentLogos)
        }
        row {
            ValueRow("Agent portrait", detail = "Show each bot's agent picture, or keep your icon large with the agent's logo in the corner.") {
                ChoicePicker(portrait, listOf(AgentPortrait.Original to "Original picture", AgentPortrait.Icon to "Icon with badge"),
                    AppearancePreferences::selectPortrait, label = "Agent portrait")
            }
        }
    }
}
