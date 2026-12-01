package com.codync.android

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.ProjectSettings
import com.codync.android.core.ProjectSettingsFile
import com.codync.android.core.ProjectSettingsFileStatus
import com.codync.android.core.ProjectSettingsOffer
import com.codync.android.core.folderName
import com.codync.android.design.*

// The default project's agent settings (`docs/features/project-agent-settings.md`): the chat's offer, and the bot
// settings' card under Workspace.

/** An offer notice: its text, then Use project settings and Not now while the bot asks ([offer] `Ask`), or the answer;
 *  [answer] sends the choice. */
@Composable internal fun ProjectSettingsNotice(entry: Entry, offer: ProjectSettingsOffer?, busy: Boolean, answer: (Boolean) -> Unit) {
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(tr(entry.text), style = Type.footnote, color = Palette.secondary, textAlign = TextAlign.Center)
        AnimatedContent(offer, transitionSpec = { fadeIn(Motion.fade()) togetherWith fadeOut(Motion.fade()) using SizeTransform(clip = false) },
            label = "Project settings offer") { shown ->
            when {
                shown == ProjectSettingsOffer.Ask && busy -> Spinner(14.dp)
                shown == ProjectSettingsOffer.Ask -> Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PrimaryButton("Use project settings") { answer(true) }
                    SecondaryButton("Not now") { answer(false) }
                }
                else -> shown?.caption?.let { Text(tr(it), style = Type.caption, color = Palette.tertiary, textAlign = TextAlign.Center) }
            }
        }
    }
}

/** Bot settings' own card under Workspace, once the bot's default project has agent settings: the switch (saved at once,
 *  not with the form), where they come from, then each file. */
@Composable internal fun ProjectAgentSettings(state: AppState, store: AppStore, bot: Bot, settings: ProjectSettings) {
    CardSection("Project agent settings") {
        row {
            CodyncSwitch(settings.on, { store.setProjectSettings(bot, it) }, Modifier.fillMaxWidth(), enabled = projectSettingsKey(bot) !in state.busy) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(tr("Use the project's agent settings in the chat"), style = Type.body, color = Palette.text)
                    Text(tr("From {name}").replace("{name}", folderName(settings.project)), style = Type.caption, color = Palette.secondary,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(tr("Live links: edits in the project apply here. Off removes the links; the project's files stay."), style = Type.caption,
                        color = Palette.secondary)
                }
            }
        }
        settings.files.forEach { file -> row { ProjectFileRow(state, file) } }
    }
}

/** One file: its path, then its agent and how the bot uses it, with what to do about it and `.mcp.json`'s servers or error. */
@Composable private fun ProjectFileRow(state: AppState, file: ProjectSettingsFile) {
    Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        AgentIcon(agentRegistry(state, file.agent), 18.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(file.path, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val status = file.statusTitle?.let { tr(it) + (file.at?.takeIf { file.status == ProjectSettingsFileStatus.Layered }?.let { at -> " · $at" } ?: "") }
            Text(listOfNotNull(backendName(state, file.agent), status).joinToString(" · "), style = Type.caption, color = Palette.secondary)
            file.fix?.let { Text(tr(it), style = Type.caption, color = Palette.secondary) }
            file.servers?.forEach { server ->
                val runsAs = server.runsAs?.takeIf { server.renamed }
                Text(if (runsAs != null) server.name + " · " + tr("runs as {name}").replace("{name}", runsAs) else server.name,
                    style = Type.caption.monospaced, color = Palette.secondary)
            }
            file.error?.let { Text(it, style = Type.caption, color = Palette.danger) }
        }
    }
}
