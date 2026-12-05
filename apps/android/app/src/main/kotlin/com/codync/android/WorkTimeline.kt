package com.codync.android

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.core.ReplyThread
import com.codync.android.core.WorkTask
import com.codync.android.core.workSections
import com.codync.android.design.*

/**
 * What the bot does, on its details' Details page (iOS `WorkTimeline`, with what it does later and keeps running in
 * between), top to bottom, empty sections left out: Threads (while a task is live or waiting: the threads in its seats,
 * of the most allowed, a faint row per seat not in use), Outside the limit (dashed: the threads that take no seat and
 * its group reply threads), Event box (what waits for a thread, numbered in the order it will be taken), Later (its
 * follow-ups), Routines, Dev servers and Recent (tasks ended in the last day). A row opens its task's thread
 * (`openThread`), one that needs the user too (its card shows there), else its card in the chat (`openCard`); a group
 * reply thread's opens that group's chat (`openChat`, with the group's id). `routineId`: open on that routine's editor.
 * `openSettings`: the bot's Settings page, where slowing down near the usage limit is turned off.
 */
@Composable internal fun WorkTimeline(bot: Bot, state: AppState, store: AppStore, routineId: String?, openCard: ((WorkTask) -> Unit)?,
    openSettings: () -> Unit, openChat: (String) -> Unit, openThread: (WorkTask) -> Unit) {
    val work = workSections(bot.work, bot.maxThreads)
    WorkRowsHost(bot, state, store, openCard, openThread, openSettings) { rows ->
        /** [tasks]' rows under [title] and what its heading carries ([count]); [list]: how they're listed; then a row per
         *  seat not in use ([free]) and per group reply thread ([replies]); drawn in [style]. */
        @Composable fun Section(title: String, tasks: List<WorkTask>, count: String? = null, list: WorkRowList = WorkRowList.Plain, free: Int = 0,
            replies: List<ReplyThread> = emptyList(), style: CardStyle = LocalCardStyle.current) {
            if (tasks.isEmpty() && free == 0 && replies.isEmpty()) return
            CardSection(title, style = style, accessory = { count?.let { Text(it, style = Type.footnote.monospacedDigit, color = Palette.tertiary) } }) {
                rows(tasks, list)
                repeat(free) { row { FreeRow() } }
                for (reply in replies) row(onClick = {
                    Analytics.capture(AnalyticsEvent.OutsideThreadOpened(OutsideThreadKind.Reply))
                    openChat(reply.group)
                }) { ReplyRow(reply, state.bots) }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(28.dp)) {
            // Only while something is live or waiting: an idle bot's details have no row of free threads.
            if (work.threads.isNotEmpty() || work.outside.isNotEmpty() || work.box.isNotEmpty()) {
                Section("Threads", work.threads, count = "${work.inUse} / ${work.atOnce ?: "∞"}", free = work.free)
            }
            // Kept while the card folds away, so it leaves with its last rows.
            val outside = lastOf((work.outside to bot.replyThreads).takeIf { (tasks, replies) -> tasks.isNotEmpty() || replies.isNotEmpty() })
            AnimatedVisibility(work.outside.isNotEmpty() || bot.replyThreads.isNotEmpty(), enter = expandVertically(Motion.layout()) + fadeIn(Motion.fade()),
                exit = shrinkVertically(Motion.layout()) + fadeOut(Motion.fade())) {
                outside?.let { (tasks, replies) ->
                    Section("Outside the limit", tasks, count = "${tasks.size + replies.size}", list = WorkRowList.Outside, replies = replies, style = CardStyle.Dashed)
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
