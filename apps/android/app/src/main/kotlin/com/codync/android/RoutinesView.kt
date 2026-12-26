package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.LinkState
import com.codync.android.core.canEdit
import com.codync.android.design.*
import kotlinx.coroutines.delay

/**
 * What the bot set itself to do later, on its details' Details page above its routines ([RoutinesView] keeps the
 * listing current); nothing with none. A follow-up is the bot's own one-off, not a standing routine: a dashed
 * outline, a clock and a way to drop it.
 */
@Composable internal fun FollowUpsSection(bot: Bot, state: AppState, store: AppStore) {
    val followUps = state.routines[bot.id]?.followUps.orEmpty()
    if (followUps.isEmpty()) return
    val idle = state.actualConnection is LinkState.Ready && "routines:${bot.id}" !in state.busy
    Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        SectionHeading("Later", Modifier.padding(start = Space.s2))
        for (followUp in followUps) {
            Row(Modifier.outlinedCard(vertical = 0.dp, dashed = true), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.s10)) {
                Symbol("clock", Modifier.padding(top = Space.s12), size = 13.dp, tint = Palette.secondary)
                Column(Modifier.weight(1f).padding(vertical = Space.s10), verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Text(followUp.note, style = Type.footnote, color = Palette.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(tr(followUp.line(appFormat()::time, appFormat()::dateTime)), style = Type.caption, color = Palette.secondary)
                }
                IconButton("Cancel follow-up", "xmark", Modifier.padding(top = Space.s2).offset(x = 6.dp), enabled = idle) {
                    store.cancelFollowUp(bot.id, followUp.id)
                }
            }
        }
    }
}

/**
 * A bot's routines, on its details' Details page (iOS `RoutinesView`); a row opens its editor.
 * `initialId`: open on that routine's editor (a run's notice in the chat was tapped).
 */
@Composable fun RoutinesView(bot: Bot, state: AppState, store: AppStore, initialId: String?) {
    val online = state.actualConnection is LinkState.Ready
    val listing = state.routines[bot.id]
    val busy = "routines:${bot.id}" in state.busy
    // The open editor: on a routine (its id), or "" setting up a new one.
    var editing by remember(bot.id) { mutableStateOf(initialId) }
    LaunchedEffect(bot.id, online) { if (online) while (true) { store.loadRoutines(bot.id); delay(3_000) } }
    // One group, like the page's other sections: a row per routine, or the one line that says how to get one.
    Column(verticalArrangement = Arrangement.spacedBy(Space.s10)) {
        val routines = listing?.routines.orEmpty()
        val add: @Composable RowScope.() -> Unit = { IconButton("Set up a routine", "plus", enabled = online) { editing = "" } }
        CardSection("Routines", footer = if (routines.isNotEmpty()) null
            else if (listing != null) "No routines yet. Ask the bot for one, or set it up yourself with +." else "Loading routines…", accessory = add) {
            for (routine in routines) row {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s12)) {
                    Column(Modifier.weight(1f).plainButton { editing = routine.id }, verticalArrangement = Arrangement.spacedBy(Space.s2)) {
                        Text(routine.name, style = Type.body, color = Palette.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(listing?.summary(routine, appFormat()::time, translator()).orEmpty(), style = Type.caption,
                            color = if (routine.lastError == null && routine.needsSetup == null) Palette.tertiary else Palette.danger, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    CodyncSwitch(routine.enabled, { store.routineAction(bot.id, routine.id, "setRoutineEnabled", it) },
                        Modifier.width(34.dp).semantics { contentDescription = routine.name }, enabled = online && !busy) {}
                }
            }
        }
    }
    // Item-based, so the editor always gets the routine it was opened on; it opens once that routine is listed.
    CodyncSheet(editing?.takeIf { listing.canEdit(it) }, { editing = null }) { id ->
        // The list is part of the bot's details; a routine's editor is the routines screen, as on the iPhone.
        AnalyticsOnAppear(AnalyticsEvent.ScreenViewed(AnalyticsScreen.Routines))
        RoutineEditor(bot.id, listing?.routines?.firstOrNull { it.id == id }, state, store) { saved ->
            // A new webhook routine stays open: its URL and key exist only now.
            editing = if (id.isEmpty() && saved?.hasWebhook == true) saved.id else null
        }
    }
}
