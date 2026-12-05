package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.TaskKind

// A plan link under a thread's bar pushes the thread it names over the one it is on (as iOS does), so Back returns there;
// the Threads tab and the bot's Details both keep their threads this way.

/**
 * [stack] with [page] pushed on top; a page [stack] already holds is gone back to instead (a plan's working thread
 * linking back to the plan), so no page is in the stack twice.
 */
internal fun <T> pushed(stack: List<T>, page: T): List<T> =
    stack.indexOf(page).let { at -> if (at >= 0) stack.take(at + 1) else stack + page }

/** [stack] once [bot]'s plan link to task [taskId] opened [page] (`plan_link_opened`: stacked when the stack grew). */
internal fun <T> openPlanLink(bot: Bot, taskId: String, stack: List<T>, page: T): List<T> {
    val next = pushed(stack, page)
    val to = if (bot.work.firstOrNull { it.id == taskId }?.kind == TaskKind.Plan) PlanLink.Plan else PlanLink.Working
    Analytics.capture(AnalyticsEvent.PlanLinkOpened(to, stacked = next.size > stack.size))
    return next
}
