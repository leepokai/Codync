package com.codync.android.screenshots

import org.junit.Test

/** A bot's details: its work, computer, library, memory, settings and routines. */
class DetailScreensTest : Screens() {
    @Test fun `bot-details`() = screen(1300) { details("Scout") }
    @Test fun `bot-computer`() = screen(1700) { details("Scout", "Computer") }
    @Test fun library() = screen(twist = { answer("library", LIBRARY) }) { details("Atlas", "Library") }
    @Test fun memory() = screen { details("Quill", "Memory") }
    @Test fun `memory-yours`() = screen { details("Quill", "Memory"); tap("About you") }
    @Test fun `memory-dreams`() = screen(1200) { details("Quill", "Memory"); tap("Dreams") }
    @Test fun `memory-about`() = screen { details("Quill", "Memory"); tap("Dreams"); tap("About dreaming") }
    @Test fun `memory-note`() = screen { details("Scout", "Memory"); tap("projects/"); tap("release.md") }
    @Test fun `memory-new`() = screen { details("Quill", "Memory"); tap("New note") }
    @Test fun `memory-edit`() = screen { details("Quill", "Memory"); tap("Edit MEMORY.md") }
    @Test fun `memory-import`() = screen(twist = { answer("memoryImportSources", MEMORIES) }) { details("Quill", "Memory"); tap("Import from Claude Code") }
    @Test fun `bot-settings`() = screen(4200) { details("Scout", "Settings") }
    @Test fun `bot-fallbacks`() = screen(1300, twist = { tell("quill", ON_FALLBACK) }) { details("Quill", "Settings") }
    @Test fun `bot-project`() = screen(4200) { details("Reviewer", "Settings") }
    @Test fun `bot-servers`() = screen(1300, twist = { tell("scout", SERVERS) }) { details("Scout") }
    @Test fun `bot-avatar`() = screen { details("Scout", "Settings"); reach("Edit Bot avatar"); tap("Edit Bot avatar") }
    @Test fun `bot-template`() = screen { details("Scout"); tap("Create template") }
    @Test fun notice() = screen { details("Scout", "Settings"); tap("About fallbacks") }
    @Test fun routine() = screen(1500) { details("Scout"); tap("Set up a routine") }
    @Test fun `routine-editor`() = screen(1500) { details("Scout"); tap("Last run failed") }
    @Test fun `routine-custom`() = screen(1500) { details("Scout"); tap("Set up a routine"); tap("Custom") }
    @Test fun `routine-webhook`() = screen(1500) { details("Scout"); tap("When a GitHub release is published"); tap("Webhook") }
    @Test fun `routine-delete`() = screen { details("Scout"); tap("Last run failed"); tap("Delete routine") }
    @Test fun `routine-zone`() = screen { details("Scout"); tap("Set up a routine"); tap("Time zone") }
    @Test fun `thread-in-details`() = screen { details("Scout"); tap("Add a weekly pace chart") }

    private companion object {
        val LIBRARY = """{"items": [
            {"kind": "artifact", "at": 1781686560000, "artifact": {"id": "pace-report", "botId": "atlas", "title": "Weekly pace report", "size": 18420}},
            {"kind": "attachment", "at": 1781686200000, "entryId": "a1", "file": {"id": "${fileId("file-chart")}", "name": "weekly-pace.png", "size": 1041}},
            {"kind": "file", "at": 1781599260000, "entryId": "a3", "file": {"id": "${fileId("file-totals")}", "name": "weekly-totals.csv", "size": 57, "sha256": ""}}]}"""
        const val MEMORIES = """{"sources": [{"folder": "/Users/demo/code/pace", "memory": "- Weeks are in UTC.", "notes": [
            {"file": "release.md", "description": "Release steps and where the checklist lives", "tokens": 140, "as": "projects/release.md"},
            {"file": "runner.md", "type": "user", "description": "Runs in the evening", "tokens": 60, "as": "user/runner.md", "imported": true}]}]}"""
        const val SERVERS = """{"maxThreads": 3, "devServers": [
            {"id": "server-1", "name": "web", "command": "npm run dev", "folder": "/Users/demo/code/pace", "status": "running", "startedAt": 1781688000000,
                "ports": [{"port": 5173, "local": "http://localhost:5173", "remote": ["http://macbook-pro.local:5173"]}]},
            {"id": "server-2", "name": "api", "command": "npm run api", "folder": "/Users/demo/code/pace", "status": "failed", "exitCode": 1}]}"""
    }
}
