package com.codync.android

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.WorkTask
import com.codync.android.core.workSections
import com.codync.android.design.*

/**
 * What the bot does, on its details' Details page (iOS `WorkTimeline`, with what it does later and keeps running in
 * between), top to bottom, empty sections left out: Threads (while a task is live or waiting, or a group reply thread
 * works: a card of the threads in its seats, of the most allowed, and a faint row per seat not in use, then a card of
 * what runs outside the limit, each row with an ⓘ that says so: the threads that take no seat and its group reply
 * threads), Event box (what waits for a thread, numbered in the order it will be taken), Later (its follow-ups),
 * Routines, Dev servers and Recent (tasks ended in the last day). A row opens its task's thread (`openThread`), one that
 * needs the user too (its card shows there), else its card in the chat (`openCard`); a group reply thread's opens that
 * group's chat (`openChat`, with the group's id). `routineId`: open on that routine's editor. `openSettings`: the bot's
 * Settings page, where slowing down near the usage limit is turned off.
 */
@Composable internal fun WorkTimeline(bot: Bot, state: AppState, store: AppStore, routineId: String?, openCard: ((WorkTask) -> Unit)?,
    openSettings: () -> Unit, openChat: (String) -> Unit, openThread: (WorkTask) -> Unit) {
    val work = workSections(bot.work, bot.maxThreads)
    WorkRowsHost(bot, state, store, openCard, openThread, openSettings) { rows ->
        /** [tasks]' rows under [title] and what its heading carries ([count]); [list]: how they're listed. */
        @Composable fun Section(title: String, tasks: List<WorkTask>, count: String? = null, list: WorkRowList = WorkRowList.Plain) {
            if (tasks.isEmpty()) return
            CardSection(title, accessory = { count?.let { Count(it) } }) { rows(tasks, list) }
        }
        /** The rows outside the limit: the threads that take no seat, then the group reply threads. */
        fun CardRows.outside() {
            rows(work.outside, WorkRowList.Outside)
            for (reply in bot.replyThreads) row(onClick = {
                Analytics.capture(AnalyticsEvent.OutsideThreadOpened(OutsideThreadKind.Reply))
                openChat(reply.group)
            }) { ReplyRow(reply, state.bots) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(28.dp)) {
            if (work.showsThreads(bot.replyThreads.isNotEmpty())) {
                val seats = work.threads.isNotEmpty() || work.free > 0
                // Two cards under the one heading: the seats, then what runs beside them, dashed (each card only with
                // rows; with no seats to list, the heading's own card is the dashed one).
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    CardSection("Threads", style = if (seats) LocalCardStyle.current else CardStyle.Dashed, accessory = { Count("${work.inUse} / ${work.atOnce ?: "∞"}") }) {
                        if (seats) {
                            rows(work.threads, WorkRowList.Plain)
                            repeat(work.free) { row { FreeRow() } }
                        } else outside()
                    }
                    if (seats && (work.outside.isNotEmpty() || bot.replyThreads.isNotEmpty())) CardSection(style = CardStyle.Dashed) { outside() }
                }
            }
            Section("Event box", work.box, count = "${work.box.size}", list = WorkRowList.Numbered)
            FollowUpsSection(bot, state, store)
            RoutinesView(bot, state, store, routineId)
            if (bot.devServers.isNotEmpty()) DevServersSection(bot, store)
            Section("Recent", work.recent)
        }
    }
}

/** A heading's count: how many run of the most allowed, how many wait. */
@Composable private fun Count(text: String) = Text(text, style = Type.footnote.monospacedDigit, color = Palette.tertiary)
