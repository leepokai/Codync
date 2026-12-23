package com.codync.android.screenshots

import org.junit.Test

/** A bot's details: its work, computer, library, memory, settings and routines. */
class DetailScreensTest : Screens() {
    @Test fun `bot-details`() = screen(1300) { details("Scout") }
    @Test fun `bot-computer`() = screen(1700) { details("Scout", "Computer") }
    @Test fun `bot-screen`() = screen(twist = { tell(SCREEN) }) { details("Scout", "Computer") }
    @Test fun `bot-offline`() = screen { unplug(); details("Scout", "Computer") }
    @Test fun library() = screen(twist = { answer("library", LIBRARY) }) { details("Atlas", "Library") }
    @Test fun `library-empty`() = screen { details("Pacer", "Library") }
    @Test fun memory() = screen { details("Quill", "Memory") }
    @Test fun `memory-yours`() = screen(1200) { details("Quill", "Memory"); tap("About you") }
    @Test fun `memory-dreams`() = screen(1200) { details("Quill", "Memory"); tap("Dreams") }
    @Test fun `memory-about`() = screen { details("Quill", "Memory"); tap("Dreams"); tap("About dreaming") }
    @Test fun `memory-note`() = screen { details("Scout", "Memory"); tap("projects/"); tap("release.md") }
    @Test fun `memory-new`() = screen { details("Quill", "Memory"); tap("New note") }
    @Test fun `memory-edit`() = screen { details("Quill", "Memory"); tap("Edit MEMORY.md") }
    @Test fun `memory-changed`() = screen(1000, twist = { answer("saveMemoryFile", CHANGED) }) { details("Quill", "Memory"); tap("Edit MEMORY.md"); tap("Save") }
    @Test fun `memory-history`() = screen(twist = { answer("memoryFile", VERSIONS, about = """{"file": "release.md"}""") }) {
        details("Quill", "Memory"); hold("release.md"); tap("History")
    }
    @Test fun `memory-models`() = screen(1200, twist = { tell("pilot", """{"dreamModelRule": "perAgent"}""") }) { details("Pilot", "Memory"); tap("Dreams") }
    @Test fun `memory-dream-agent`() = screen(twist = { tell("pilot", """{"dreamAgent": {"backend": "codex"}}""") }) { details("Pilot", "Memory"); tap("Dreams") }
    @Test fun `memory-harness`() = screen(twist = { tell("quill", """{"harnessMemory": false}""") }) {
        details("Quill", "Memory"); tap("About Claude Code's own memory")
    }
    @Test fun `memory-both`() = screen(twist = { tell("quill", """{"harnessMemory": true, "codyncMemory": false}""") }) { details("Quill", "Memory"); tap("Codync's memory") }
    @Test fun `memory-own`() = screen(twist = {
        tell("quill", """{"harnessMemory": true}""")
        answer("memory", OWN, about = """{"botId": "quill"}""")
    }) { details("Quill", "Memory"); tap("Claude Code") }
    @Test fun `memory-import`() = screen(twist = { answer("memoryImportSources", MEMORIES) }) { details("Quill", "Memory"); tap("Import from Claude Code") }
    @Test fun `memory-imported`() = screen(twist = { answer("memoryImportSources", MEMORIES); answer("importMemory", IMPORTED) }) {
        details("Quill", "Memory"); tap("Import from Claude Code"); tap("Import 1")
    }
    @Test fun `bot-settings`() = screen(4500) { details("Scout", "Settings") }
    @Test fun `bot-fallbacks`() = screen(1300, twist = { tell("quill", ON_FALLBACK) }) { details("Quill", "Settings") }
    @Test fun `bot-agent`() = screen(1300) { details("Quill", "Settings"); tap("Claude Code · Default login profile · Sonnet · Medium") }
    @Test fun `bot-fallback`() = screen(1300) { details("Quill", "Settings"); tap("Codex · Default login profile · Default") }
    @Test fun `bot-fallback-menu`() = screen(1300) { details("Quill", "Settings"); tap("Add fallback") }
    @Test fun `bot-project`() = screen(4900) { details("Reviewer", "Settings") }
    @Test fun `bot-workspace`() = screen(twist = {
        tell("""{"projects": false}""")
        tell("reviewer", """{"managedWorkspace": false, "cwd": "/Users/demo/code/pace", "gitRepo": true, "threadWorktrees": true}""")
    }) { unplug(); details("Reviewer", "Settings"); reach("Workspace") }
    @Test fun `bot-servers`() = screen(1300, twist = { tell("scout", SERVERS) }) { details("Scout") }
    @Test fun `bot-logs`() = screen(1300, twist = { tell("scout", SERVERS); answer("devServerLogs", """{"text": "$ npm run api\nError: listen EADDRINUSE: address already in use :::4000"}""") }) {
        details("Scout"); tap("api")
    }
    @Test fun `bot-groups`() = screen(1300, twist = { tell("scout", """{"groupChats": [{"group": "ship", "status": "working", "activity": "Reading the notes", "startedAt": 1781689080000}]}""") }) {
        details("Scout")
    }
    @Test fun `bot-limits`() = screen(6100, twist = {
        tell("reviewer", LIMITED)
        tell("""{"sandbox": {"support": "partial", "gaps": ["Unix sockets", "Local ports"]}}""")
    }) { details("Reviewer", "Settings") }
    @Test fun `bot-reach`() = screen(5000, twist = {
        tell("scout", """{"offeredToNetwork": true, "reachableByAssistants": true, "threadFallbacks": [{"backend": "claude"}],
            "threadAgent": {"backend": "codex", "model": "gpt-5"}}""")
        tell("""{"network": {"joined": true, "assistants": true, "assistantsAvailable": true}}""")
    }) { details("Scout", "Settings") }
    @Test fun `bot-elsewhere`() = screen(2200, twist = { answer("botComputers", ELSEWHERE) }) { details("Scout", "Computer") }
    @Test fun `bot-elsewhere-folder`() = screen(1700) { details("Scout", "Computer"); reach("Add folder"); tap("Add folder") }
    @Test fun `bot-logs-failed`() = screen(1300, twist = { tell("scout", SERVERS); refuse("devServerLogs", "This server is gone.") }) { details("Scout"); tap("api") }
    @Test fun `bot-domain`() = screen(twist = { tell("reviewer", LIMITED) }) { details("Reviewer", "Settings"); reach("Add domain"); tap("Add domain") }
    @Test fun `bot-folders`() = screen(twist = { tell("reviewer", LIMITED) }) { details("Reviewer", "Settings"); reach("Shared folders"); tap("Shared folders") }
    @Test fun `bot-avatar`() = screen { details("Scout", "Settings"); reach("Edit Bot avatar"); tap("Edit Bot avatar") }
    @Test fun `bot-template`() = screen { details("Scout"); tap("Create template") }
    @Test fun notice() = screen { details("Scout", "Settings"); tap("About fallbacks") }
    @Test fun routine() = screen(1500) { details("Scout"); tap("Set up a routine") }
    @Test fun `routine-editor`() = screen(1500) { details("Scout"); tap("Last run failed") }
    @Test fun `routine-custom`() = screen(1500) { details("Scout"); tap("Set up a routine"); tap("Custom") }
    @Test fun `routine-hourly`() = screen(1500) {
        details("Scout"); tap("Set up a routine")
        computers[0].answer("routineSchedule", """{"draft": {"calendarStyle": "hourly", "zone": "UTC"}, "triggers": [], "summary": "Every hour", "nextRunAt": 1781690400000}""")
        tap("Hourly")
    }
    @Test fun `routine-webhook`() = screen(1500) { details("Scout"); tap("When a GitHub release is published"); tap("Webhook") }
    @Test fun `routine-delete`() = screen { details("Scout"); tap("Last run failed"); tap("Delete routine") }
    @Test fun `routine-zone`() = screen { details("Scout"); tap("Set up a routine"); tap("Time zone") }
    @Test fun `thread-in-details`() = screen { details("Scout"); tap("Add a weekly pace chart") }

    private companion object {
        val LIBRARY = """{"items": [
            {"kind": "artifact", "at": 1781686560000, "artifact": {"id": "pace-report", "botId": "atlas", "title": "Weekly pace report", "size": 18420}},
            {"kind": "attachment", "at": 1781686200000, "entryId": "a1", "file": {"id": "00000000-0000-4000-8000-000000000001", "name": "weekly-pace.png", "size": 1041}},
            {"kind": "file", "at": 1781599260000, "entryId": "a3", "file": {"id": "00000000-0000-4000-8000-000000000002", "name": "weekly-totals.csv", "size": 57, "sha256": ""}}]}"""
        const val MEMORIES = """{"sources": [{"folder": "/Users/demo/code/pace", "memory": "- Weeks are in UTC.", "notes": [
            {"file": "release.md", "description": "Release steps and where the checklist lives", "tokens": 140, "as": "projects/release.md"},
            {"file": "runner.md", "type": "user", "description": "Runs in the evening", "tokens": 60, "as": "user/runner.md", "imported": true}]}]}"""
        const val ELSEWHERE = """{"inNetwork": true, "computers": [
            {"computer": "mac-mini", "computerId": "demo-mac-mini", "network": "home", "online": true, "reach": "ready", "allowed": {"files": true, "folders": ["/Users/demo/projects/site"]},
                "pending": {"files": true, "shell": true, "folders": ["/Users/demo/projects/site"]}, "sandboxSupport": "partial", "sandboxGaps": "local ports", "os": "macos", "version": "2.65.0"},
            {"computer": "build-box", "computerId": "demo-build-box", "network": "home", "online": true, "reach": "ready",
                "allowed": {"files": true, "shell": true, "sandbox": "on", "folders": []}, "sandboxSupport": "none", "os": "linux", "version": "2.65.0"},
            {"computer": "old-laptop", "computerId": "demo-old-laptop", "network": "home", "online": true, "reach": "tooOld", "os": "linux", "version": "2.40.0"}]}"""
        const val LIMITED = """{"maxThreads": 3, "slowNearLimit": true, "slowNearLimitPercent": 80, "pauseNearLimit": true, "pauseNearLimitPercent": 95, "sharedFolders": {"/Users/demo/code/pace": ["node_modules", ".venv"]},
            "sandbox": {"hold": "codync", "isolateApps": false, "inEffect": "codync", "own": {"state": "off"}, "network": "allowlist",
                "domains": ["registry.npmjs.org", "*.example.com"], "localPorts": [5432], "folders": [{"path": "/Users/demo/.codync/bots/reviewer/workspace", "kind": "own"},
                {"path": "/Users/demo/code/pace", "kind": "project"}, {"path": "/Users/demo/code/site", "kind": "added", "refused": "This folder is gone."}]},
            "projectSettings": {"project": "/Users/demo/code/pace", "state": "on", "files": [{"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude", "category": "instructions", "status": "kept"},
                {"path": ".claude/skills/release", "name": "release", "agent": "claude", "category": "skills", "status": "layered", "at": ".claude/skills/pace-release"},
                {"path": ".claude/skills/notes", "name": "notes", "agent": "claude", "category": "skills", "status": "untrusted"},
                {"path": ".mcp.json", "name": ".mcp.json", "agent": "claude", "category": "mcp", "status": "failed", "error": "Line 4 is not valid JSON.",
                    "servers": [{"name": "postgres", "as": "postgres"}, {"name": "memory", "as": "project-memory"}]}]}}"""
        const val IMPORTED = """{"imported": [{"file": "release.md", "as": "projects/release.md"}],
            "skipped": [{"file": "keys.md", "reason": "secret"}, {"file": "chart.md", "reason": "exists"}]}"""
        const val CHANGED = """{"conflict": {"file": "MEMORY.md", "hash": "other", "content": "- Weeks are in UTC.\n- The chart starts twelve weeks ago."}}"""
        const val VERSIONS = """{"file": "release.md", "content": "- A version bump on main is the only release trigger.", "hash": "demo", "versions": [
            {"id": 3, "author": "bot", "authorBot": "quill", "at": 1781647260000, "content": "- A version bump on main is the only release trigger."},
            {"id": 2, "author": "dream", "at": 1781497260000, "content": "- Releases start from a tag.\n- The checklist lives in docs/release.md."},
            {"id": 1, "author": "app", "at": 1781324460000, "content": "- Releases start from a tag."}]}"""
        const val OWN = """{"shared": true, "yours": {"used": 0, "cap": 400}, "bot": {"used": 0, "cap": 1200}, "dreams": [],
            "projectMemory": {"path": "/Users/demo/.claude/projects/pace/memory/MEMORY.md", "text": "- Run npm test before a commit.\n- Weeks start on Monday."}}"""
        const val SERVERS = """{"maxThreads": 3, "devServers": [
            {"id": "server-1", "name": "web", "command": "npm run dev", "folder": "/Users/demo/code/pace", "status": "running", "startedAt": 1781688000000,
                "ports": [{"port": 5173, "local": "http://localhost:5173", "remote": ["http://macbook-pro.local:5173"]}]},
            {"id": "server-2", "name": "api", "command": "npm run api", "folder": "/Users/demo/code/pace", "status": "failed", "exitCode": 1}]}"""
    }
}
