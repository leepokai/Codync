package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.focusWorkflows
import org.junit.Test

/** The Threads and Workflows tabs, and what opens from them. */
class WorkScreensTest : Screens() {
    @Test fun threads() = screen { page(LinkPage.Threads) }
    @Test fun `threads-filter-menu`() = screen { page(LinkPage.Threads); tap("Computers, 2 connected. Filter conversations") }
    @Test fun `threads-search`() = screen { page(LinkPage.Threads); tap("Search"); type("notes") }
    @Test fun `thread-menu`() = screen { page(LinkPage.Threads); hold(CHART) }
    @Test fun `thread-rename`() = screen { page(LinkPage.Threads); hold(CHART); tap("Rename") }
    @Test fun thread() = screen { page(LinkPage.Threads); tap(CHART) }
    @Test fun `thread-working`() = screen { page(LinkPage.Threads); tap("Fix the flaky sync test") }
    @Test fun `thread-stop`() = screen { page(LinkPage.Threads); tap("Fix the flaky sync test"); tap("Stop") }
    @Test fun `thread-approval`() = screen { page(LinkPage.Threads); tap("Deploy the staging build") }
    @Test fun `thread-failed`() = screen { page(LinkPage.Threads); tap("Today 4:41\u202fAM") }
    @Test fun `thread-told`() = screen { page(LinkPage.Threads); tap(CHART); tap("What it was told") }
    @Test fun `thread-model`() = screen(twist = { tell("task-thread-chart", RUNS_ON) }) { page(LinkPage.Threads); tap(CHART); tap("Model") }
    @Test fun `thread-usage`() = screen(twist = { tell("task-thread-chart", RUNS_ON) }) { page(LinkPage.Threads); tap(CHART); tap("Usage, Weekly · 47% used") }
    @Test fun `threads-empty`() = screen(twist = { forget() }) { page(LinkPage.Threads) }
    @Test fun `thread-plan`() = screen { page(LinkPage.Threads); tap("Offline sync") }
    @Test fun plan() = screen { page(LinkPage.Threads); tap("Offline sync"); tap("Plan") }
    @Test fun `thread-new`() = screen { page(LinkPage.Threads); tap("New thread") }
    @Test fun `thread-folder`() = screen { page(LinkPage.Threads); tap("New thread"); tap("Workspace"); tap("Browse other folders") }

    @Test fun workflows() = screen { page(LinkPage.Workflows) }
    @Test fun `workflow-menu`() = screen { page(LinkPage.Workflows); hold("Weekly release") }
    @Test fun workflow() = screen(1000) { open(RELEASE) }
    @Test fun `workflow-mode`() = screen { open(RELEASE); tap("Mode") }
    @Test fun `workflow-lines`() = screen(1000) { open(RELEASE); tap("Mode"); tap("Line mode") }
    @Test fun `workflow-run`() = screen(1200) { open(RELEASE, "flow-run-12") }

    private fun StoryApp.open(workflow: String, run: String? = null) {
        accounts.focusWorkflows(computers[0].id, workflow, run)
        settle()
    }

    private companion object {
        const val CHART = "Add a weekly pace chart"
        const val RELEASE = "flow-release"
        const val RUNS_ON = """{"model": {"model": "gpt-5", "options": {}}, "plan": {"id": "seven_day", "label": "Weekly", "percent": 47, "level": "low", "resetsAt": 1782031260000},
            "context": {"used": 84000, "size": 200000}}"""
    }
}
