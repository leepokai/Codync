package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.TaskWords
import com.codync.android.core.WorkTask
import com.codync.android.design.*
import kotlinx.coroutines.CancellationException

/**
 * A task's details (iOS `TaskWordsSheet`): what it was handed out with, and what was said about it since, each with who
 * and when. From a thread's title, and from the row of a task that waits.
 */
@Composable internal fun TaskWordsSheet(bot: Bot, task: WorkTask, store: AppStore) {
    var words by remember(task.id) { mutableStateOf<TaskWords?>(null) }
    var error by remember(task.id) { mutableStateOf<String?>(null) }
    var attempt by remember(task.id) { mutableIntStateOf(0) }
    // Read again as more is said meanwhile; counted once, as it opens.
    LaunchedEffect(task.id, task.later, attempt) {
        try {
            words = store.taskWords(bot.id, task.id, opened = words == null)
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error = failure.message ?: "Couldn't complete the action." }
    }
    Column {
        ModalHeader({ HeaderTitle(task.title) })
        CardForm(padding = PaddingValues(start = Space.s20, end = Space.s20, bottom = Space.s20)) {
            val read = words
            val failure = error
            when {
                read != null -> {
                    CardSection("Brief", modifier = Modifier.testTag("task-brief")) { row { SaidWords(read.brief, bot.name) } }
                    if (read.later.isNotEmpty()) CardSection("Added later", modifier = Modifier.testTag("task-later")) {
                        for (said in read.later) row { SaidWords(said, bot.name) }
                    }
                }
                failure != null -> Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s8)) {
                    SelectionContainer { Text(tr(failure), style = Type.footnote, color = Palette.danger, textAlign = TextAlign.Center) }
                    SecondaryButton("Try again") { error = null; attempt++ }
                }
                else -> Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { Spinner(14.dp) }
            }
        }
    }
}

/** Who said it and when, over the words. */
@Composable private fun SaidWords(said: TaskWords.Said, bot: String) {
    val at = said.at?.let { RelativeTime.separator(it, tr("Today"), tr("Yesterday")) }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s4)) {
        Text(listOfNotNull(said.who(bot, translator()), at).joinToString(" · "), style = Type.caption, color = Palette.tertiary)
        SelectionContainer { Text(said.text, style = Type.body, color = Palette.text) }
    }
}
