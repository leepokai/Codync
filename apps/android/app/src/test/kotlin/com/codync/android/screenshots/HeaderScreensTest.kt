package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.design.AppLanguage
import org.junit.Test

/** A probe: a thread's bar in each state, on several phones. */
class HeaderScreensTest : Screens() {
    private val looks = listOf(Look(412), Look(375), Look(360), Look(320), Look(412, 1.3f), Look(375, 1.3f), Look(412, 2f), Look(375, 2f), Look(320, 2f), Look(360, 1f, AppLanguage.De))

    @Test fun `h1-pr-usage`() = looks(looks, twist = { state("working") }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `h2-try-again`() = looks(looks, twist = { state("failed") }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `h3-plan`() = looks(looks, twist = { tell("task-thread-plan-sync", """{"title": "$LONG", "plan": $PLAN}""") }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `h7-plan-pr`() = looks(looks, twist = {
        tell("task-thread-plan-sync", """{"title": "$LONG", "plan": $PLAN, "pr": $PULL}""")
        answer("refreshThreadPr", """{"pr": $PULL}""", """{"threadId": "thread-plan-sync"}""")
    }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `h4-menu`() = looks(looks.take(2), twist = { state("failed") }) { page(LinkPage.Threads); tap(LONG); tap("More") }
    @Test fun `h5-usage-only`() = looks(looks, twist = { tell("task-thread-chart", """{"title": "$LONG", "plan": $PLAN}""") }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `h6-short`() = looks(looks, twist = { state("failed", "Fix sync") }) { page(LinkPage.Threads); tap("Fix sync") }

    private fun StoryComputer.state(status: String, title: String = LONG) {
        val live = if (status == "working") """, "endedAt": null, "phase": "turn", "activeSince": 1781688540000, "activity": "Editing sync/queue.js"""" else ""
        tell("task-thread-chart", """{"title": "$title", "status": "$status", "pr": $PULL, "plan": $PLAN$live}""")
        answer("refreshThreadPr", """{"pr": $PULL}""", """{"threadId": "thread-chart"}""")
    }

    private companion object {
        const val LONG = "Rework the sync engine so edits made offline on two devices merge"
        const val PLAN = """{"id": "seven_day", "label": "Weekly", "percent": 47, "level": "low", "resetsAt": 1782031260000}"""
        const val PULL = """{"number": 128, "url": "https://example.com/pace/pull/128", "state": "open", "checks": "pending", "review": "reviewRequired"}"""
    }
}
