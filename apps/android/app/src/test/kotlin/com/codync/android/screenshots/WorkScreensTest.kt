package com.codync.android.screenshots

import com.codync.android.LinkPage
import com.codync.android.focusWorkflows
import org.junit.Test

/** The Threads tab and the Workflows page, and what opens from them. */
class WorkScreensTest : Screens() {
    @Test fun threads() = screen { page(LinkPage.Threads) }
    @Test fun `threads-filter-menu`() = screen { page(LinkPage.Threads); tap(FILTER) }
    @Test fun `threads-by-status`() = screen { page(LinkPage.Threads); tap(FILTER); tap("Group by status"); back() }
    @Test fun `threads-search`() = screen { page(LinkPage.Threads); tap("Search"); type("notes") }
    @Test fun `thread-menu`() = screen { page(LinkPage.Threads); hold(CHART) }
    @Test fun `thread-rename`() = screen { page(LinkPage.Threads); hold(CHART); tap("Rename") }
    @Test fun thread() = screen { page(LinkPage.Threads); tap(CHART) }
    @Test fun `thread-working`() = screen { page(LinkPage.Threads); tap("Fix the flaky sync test") }
    @Test fun browser() = screen { page(LinkPage.Threads); tap("Fix the flaky sync test"); tap("ci.pace.example.com") }
    @Test fun `thread-stop`() = screen { page(LinkPage.Threads); tap("Fix the flaky sync test"); tap("Stop") }
    @Test fun `thread-approval`() = screen { page(LinkPage.Threads); tap("Deploy the staging build") }
    @Test fun `thread-failed`() = screen { page(LinkPage.Threads); tap("Today 4:41\u202fAM") }
    /** A thread's bar with all it can hold, which still says which thread this is. */
    @Test fun `thread-crowded`() = screen(twist = {
        tell("task-thread-chart", CROWDED)
        answer("refreshThreadPr", """{"pr": $PULL}""", """{"threadId": "thread-chart"}""")
    }) { page(LinkPage.Threads); tap(LONG) }
    @Test fun `thread-told`() = screen { page(LinkPage.Threads); tap(CHART); tap("What it was told") }
    @Test fun `thread-model`() = screen(twist = { tell("task-thread-chart", RUNS_ON) }) { page(LinkPage.Threads); tap(CHART); tap("Model") }
    @Test fun `thread-usage`() = screen(twist = { tell("task-thread-chart", RUNS_ON) }) { page(LinkPage.Threads); tap(CHART); tap("Usage, Weekly · 47% used") }
    @Test fun `task-words`() = screen { page(LinkPage.Threads); tap("Draft the 1.4 release notes") ; tap("Draft the 1.4 release notes") }
    @Test fun `thread-quotes`() = screen(twist = { answer("threadEntries", QUOTES) }) { page(LinkPage.Threads); tap(CHART) }
    @Test fun `thread-request`() = screen(twist = { tell("task-thread-chart", """{"talk": false, "source": {"kind": "request", "id": "relay"},
        "worktree": {"path": "/Users/demo/code/pace/.worktrees/chart", "branch": "feat/chart"}}""") }) { page(LinkPage.Threads); tap(CHART) }
    @Test fun `thread-unread`() = screen(twist = { refuse("threadEntries", "The thread couldn't be read.") }) { page(LinkPage.Threads); tap(CHART) }
    @Test fun `thread-read-only`() = screen(twist = { tell("task-thread-plan-sync", RUNS_ON) }) { page(LinkPage.Threads); tap("Offline sync"); tap("Model") }
    @Test fun `threads-empty`() = screen(twist = { forget() }) { page(LinkPage.Threads) }
    @Test fun `thread-plan`() = screen { page(LinkPage.Threads); tap("Offline sync") }
    @Test fun plan() = screen { page(LinkPage.Threads); tap("Offline sync"); tap("Plan") }
    @Test fun `plan-versions`() = screen(twist = { answer("readPlan", VERSIONS) }) { page(LinkPage.Threads); tap("Offline sync"); tap("Plan"); tap("Versions") }
    @Test fun `thread-new`() = screen { page(LinkPage.Threads); tap("New thread") }
    @Test fun `thread-bot`() = screen { page(LinkPage.Threads); tap("New thread"); tap("Choose a bot") }
    @Test fun `thread-computer`() = screen { page(LinkPage.Threads); tap("New thread"); tap("Choose a bot"); tap("Scout"); tap("Workspace"); tap("Browse other folders") }
    @Test fun `thread-computer-folder`() = screen(twist = { answer("remoteBrowse", """{"folders": ["/Users/demo/code/pace", "/Users/demo/projects/site"]}""") }) {
        page(LinkPage.Threads); tap("New thread"); tap("Choose a bot"); tap("Scout"); tap("Workspace"); tap("Browse other folders"); tap("mac-mini")
    }
    @Test fun `thread-folder`() = screen(twist = { answer("listDirs", FOLDERS) }) { folders(); tap("/Users/demo/code/pace") }
    @Test fun `thread-folder-first`() = screen { folders() }
    @Test fun `thread-folders`() = screen(twist = { answer("listDirs", FOLDERS) }) { folders(); tap("Browse other folders"); tap("Enter folder path") }
    @Test fun `thread-folder-empty`() = screen(twist = { answer("listDirs", FOLDERS) }) { folders(); type("zz") }

    @Test fun workflows() = screen { page(LinkPage.Workflows) }
    @Test fun `workflow-menu`() = screen { page(LinkPage.Workflows); hold("Weekly release") }
    @Test fun workflow() = screen(1000) { open(RELEASE) }
    @Test fun `workflow-mode`() = screen { open(RELEASE); tap("Mode") }
    @Test fun `workflow-lines`() = screen(1000) { open(RELEASE); tap("Mode"); tap("Line mode") }
    @Test fun `workflow-run`() = screen(1200) { open(RELEASE, "flow-run-12") }

    @Test fun `workflow-runs`() = screen(twist = { answer("workflowRuns", RUNS) }) { open(RELEASE); reach("Show older runs"); tap("Show older runs") }
    @Test fun `workflow-step`() = screen(twist = { answer("workflowStep", STEP) }) { open(RELEASE, step = "step-alone") }

    /** Where a new thread may work, on this computer. */
    private fun StoryApp.folders() {
        page(LinkPage.Threads)
        tap("New thread")
        tap("Workspace")
        tap("Browse other folders")
    }

    private fun StoryApp.open(workflow: String, run: String? = null, step: String? = null) {
        accounts.focusWorkflows(computers[0].id, workflow, run, step)
        settle()
    }

    private companion object {
        const val FILTER = "Computers, 2 connected. Filter conversations"
        const val CHART = "Add a weekly pace chart"
        const val LONG = "Rework the sync engine so edits made offline on two devices merge"
        const val RELEASE = "flow-release"
        const val FOLDERS = """{"path": "/Users/demo/code", "parent": "/Users/demo", "ancestors": [{"name": "Users", "path": "/Users"},
            {"name": "demo", "path": "/Users/demo"}, {"name": "code", "path": "/Users/demo/code"}], "dirs": [{"name": "pace", "path": "/Users/demo/code/pace", "isGit": true},
            {"name": "notes", "path": "/Users/demo/code/notes"}], "recent": [{"path": "/Users/demo/code/pace", "usedAt": 1781686800000},
            {"path": "/Users/demo/projects/site", "usedAt": 1781600400000}]}"""
        const val QUOTES = """{"entries": [
            {"id": "t0", "botId": "thread-chart", "kind": "user", "data": {"text": "Add a small chart of the weekly pace.", "planContext": "Which week should it start from?\n\nTwelve weeks ago."},
                "seq": 1, "rev": 1, "turn": 1, "createdAt": 1781686860000, "updatedAt": 1781686860000},
            {"id": "t1", "botId": "thread-chart", "kind": "user", "data": {"text": "Keep the old colors.", "from": "host", "relay": true}, "seq": 2, "rev": 2, "turn": 1,
                "createdAt": 1781686920000, "updatedAt": 1781686920000},
            {"id": "t2", "botId": "thread-chart", "kind": "user", "data": {"text": "The totals moved to src/totals.js.", "mcp": {"label": "Cursor"}, "held": "ask", "status": "queued"},
                "seq": 3, "rev": 3, "turn": 1, "createdAt": 1781686980000, "updatedAt": 1781686980000},
            {"id": "t3", "botId": "thread-chart", "kind": "notice", "data": {"style": "info", "text": "Saved the plan", "planDoc": {"version": 2, "title": "Weekly chart", "savedAt": 1781687040000}},
                "seq": 4, "rev": 4, "turn": 1, "createdAt": 1781687040000, "updatedAt": 1781687040000}]}"""
        const val VERSIONS = """{"version": 2, "title": "Offline sync", "text": "# Offline sync\n\nRuns recorded offline upload in order.", "savedAt": 1781688240000,
            "versions": [{"version": 2, "title": "Offline sync", "savedAt": 1781688240000}, {"version": 1, "title": "Upload queue", "savedAt": 1781684640000}]}"""
        const val RUNS = """{"hasMore": true, "runs": [{"id": "run-12", "number": 12, "source": "schedule", "status": "approval", "startedAt": 1781686800000},
            {"id": "run-11", "number": 11, "source": "manual", "status": "done", "startedAt": 1781089020000, "endedAt": 1781089260000},
            {"id": "run-10", "number": 10, "source": "schedule", "status": "failed", "startedAt": 1780484220000, "endedAt": 1780484280000}]}"""
        const val STEP = """{"step": {"id": "step-alone", "nodeId": "notes", "kind": "agent", "title": "Relay", "status": "done", "botId": "relay", "passes": 1,
            "input": "Write the notes.", "output": "Weekly totals first, then the New Year week fix.", "startedAt": 1781686800000, "endedAt": 1781686980000}}"""
        const val PLAN = """{"id": "seven_day", "label": "Weekly", "percent": 47, "level": "low", "resetsAt": 1782031260000}"""
        const val RUNS_ON = """{"model": {"model": "gpt-5", "options": {}}, "plan": $PLAN, "context": {"used": 84000, "size": 200000}}"""
        const val PULL = """{"number": 128, "url": "https://example.com/pace/pull/128", "state": "open", "checks": "pending", "review": "reviewRequired"}"""
        const val CROWDED = """{"title": "$LONG", "status": "failed", "pr": $PULL, "plan": $PLAN}"""
    }
}
