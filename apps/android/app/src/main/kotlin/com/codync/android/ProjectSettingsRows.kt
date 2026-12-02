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
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.Entry
import com.codync.android.core.ProjectSettings
import com.codync.android.core.ProjectSettingsFile
import com.codync.android.core.ProjectSettingsFileStatus
import com.codync.android.core.ProjectSettingsGroup
import com.codync.android.core.ProjectSettingsOffer
import com.codync.android.core.folderName
import com.codync.android.core.groups
import com.codync.android.core.searchable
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
 *  not with the form), where they come from, then the files by agent and category in foldable groups, filtered past six. */
@Composable internal fun ProjectAgentSettings(state: AppState, store: AppStore, bot: Bot, settings: ProjectSettings) {
    var filter by remember { mutableStateOf("") }
    // The user's own folds, for as long as the screen is open; a group without one is open only with a problem.
    val folds = remember { mutableStateMapOf<String, Boolean>() }
    val filtering = settings.searchable && filter.isNotBlank()
    val groups = settings.groups(if (filtering) filter else "")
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
        if (settings.searchable) row { SearchField(filter, { filter = it }, prompt = "Filter files") }
        if (groups.isEmpty() && filtering) row { Text(tr("No files match"), style = Type.body, color = Palette.secondary) }
        groups.forEachIndexed { index, group ->
            if (index == 0 || groups[index - 1].agent != group.agent) row { AgentHeading(state, group.agent) }
            row {
                val open = filtering || (folds[group.id] ?: group.hasProblem)
                ProjectGroup(group, open) { folds[group.id] = !open }
            }
        }
    }
}

/** The agent a run of groups is for: its icon and name. */
@Composable private fun AgentHeading(state: AppState, agent: String) {
    Row(Modifier.semantics { heading() }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        AgentIcon(agentRegistry(state, agent), 18.dp)
        Text(backendName(state, agent), style = Type.body.semibold, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** One category's files: a heading that folds them (its title, count and status summary), then the files while [open]. */
@Composable private fun ProjectGroup(group: ProjectSettingsGroup, open: Boolean, toggle: () -> Unit) {
    Disclosure(open, toggle, Modifier.fillMaxWidth(), label = {
        Text(tr(group.category.title), style = Type.body, color = Palette.text)
        Text("${group.files.size}", Modifier.padding(start = 6.dp), style = Type.caption, color = Palette.tertiary)
        Text(summary(group), Modifier.weight(1f).padding(start = 8.dp), style = Type.caption,
            color = if (group.hasProblem) Palette.attention else Palette.secondary, textAlign = TextAlign.End, maxLines = 1,
            overflow = TextOverflow.Ellipsis)
    }) {
        Column(Modifier.padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            group.files.forEach { file -> key(file.path) { ProjectFileRow(file) } }
        }
    }
}

/** A group's statuses counted, most problematic last: "11 linked · 1 not used". The translator is read here, since
 *  `joinToString`'s lambda isn't composable. */
@Composable private fun summary(group: ProjectSettingsGroup): String {
    val translate = translator()
    return group.summary.joinToString(" · ") { (phrase, count) -> translate(phrase).replace("{count}", "$count") }
}

/** One file: its name, then how the bot uses it, with what to do about it and `.mcp.json`'s servers or error. A long
 *  press copies its full path. */
@Composable private fun ProjectFileRow(file: ProjectSettingsFile) {
    val (_, copy) = rememberCopyPath()
    Column(Modifier.fillMaxWidth().contextActions { listOf(MenuItem("Copy path", "doc.on.doc") { copy(file.path) }) },
        verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(file.displayName, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        file.statusTitle?.let { title ->
            val at = file.at?.takeIf { file.status == ProjectSettingsFileStatus.Layered }
            Text(listOfNotNull(tr(title), at).joinToString(" · "), style = Type.caption, color = Palette.secondary)
        }
        file.fix?.let { Text(tr(it), style = Type.caption, color = Palette.secondary) }
        file.servers?.forEach { server ->
            val runsAs = server.runsAs?.takeIf { server.renamed }
            Text(if (runsAs != null) server.name + " · " + tr("runs as {name}").replace("{name}", runsAs) else server.name,
                style = Type.caption.monospaced, color = Palette.secondary)
        }
        file.error?.let { Text(it, style = Type.caption, color = Palette.danger) }
    }
}
