package com.codync.android.screenshots

import com.codync.android.VoiceCallViewState
import com.codync.android.core.CallSearchResult
import com.codync.android.core.VoicePhase
import com.codync.android.core.VoiceProvider
import com.codync.android.core.VoiceState
import kotlinx.coroutines.flow.update
import org.junit.Test

/** The chats: their messages, the composer, and what opens from them. */
class ChatScreensTest : Screens() {
    @Test fun `chat-bot`() = screen { chat("relay") }
    @Test fun `chat-group`() = screen { chat("ship") }
    @Test fun `chat-approval`() = screen { chat("pacer") }
    @Test fun `chat-grant`() = screen(twist = { tell("p5", GRANT) }) { chat("pacer") }
    @Test fun `chat-grant-allow`() = screen(twist = { tell("p5", GRANT) }) { chat("pacer"); tap("Allow") }
    @Test fun `chat-domain`() = screen(twist = { tell("p5", DOMAIN) }) { chat("pacer") }
    @Test fun `chat-work`() = screen { chat("scout") }
    @Test fun `chat-notice`() = screen { chat("reviewer") }
    @Test fun `chat-files`() = screen(2600) { chat("atlas") }
    @Test fun `chat-cards`() = screen(3200) { chat("quill") }
    @Test fun `chat-working`() = screen { chat("pilot") }
    @Test fun `chat-new`() = screen(twist = { forget("relay") }) { chat("relay") }
    @Test fun `chat-offline`() = screen { unplug(); chat("relay"); type("And tag the release."); tap("Send") }
    @Test fun `chat-failed`() = screen(twist = { refuse("send", "Relay's folder is gone.") }) { chat("relay"); type("And tag the release."); tap("Send") }
    @Test fun `chat-update`() = screen(twist = { tell("""{"version": "1.0.0"}""") }) { chat("relay") }
    @Test fun `chat-fallback`() = screen(twist = { tell("quill", ON_FALLBACK) }) { chat("quill"); tap("Model") }
    @Test fun `dictation-menu`() = screen { chat("relay"); tap("Dictation engine") }
    @Test fun `permission-details`() = screen { chat("quill"); open("Details") }
    @Test fun `permission-diff`() = screen { chat("pacer"); tap("Details") }
    @Test fun conversation() = screen { chat("scout-pacer") }
    @Test fun `conversation-thread`() = screen { chat("relay-notes") }
    @Test fun `chat-full-conversation`() = screen { chat("scout"); tap("Full conversation") }
    @Test fun `chat-steps`() = screen { tap("Settings"); reach(DETAILS); tap(DETAILS); chat("pilot"); tap("Running npm test") }
    @Test fun `chat-lines`() = screen(1400, twist = {
        tell("l2", """{"data": {"text": "$LONG", "final": true, "author": "relay", "foldable": true}}""")
        tell("l4", """{"data": {"text": "The summary, read out.", "author": "relay", "final": true, "voiceNote": true,
            "files": [{"id": "${fileId("file-talk")}", "name": "summary.mp3", "size": 912384, "sha256": "${"b".repeat(64)}", "playsInChat": true}]}}""")
        tell("l6", """{"data": {"text": "Relay moved to Codex.", "agentSwitch": {"carried": "The chat, its memory and its folder."}}}""")
        tell("l7", """{"data": {"text": "Codex reached its usage limit.", "style": "error", "author": "relay", "addFallback": true,
            "resend": {"at": 1781697900000, "state": "pending"}}}""")
    }) { chat("relay") }
    @Test fun `chat-group-task`() = screen(twist = {
        tell("g5", """{"data": {"text": "Finished", "final": true, "author": "scout", "groupTask": {"bot": "scout", "task": "task-thread-chart",
            "title": "Add a weekly pace chart", "status": "done", "summary": "The chart draws the last 12 weeks."}}}""")
    }) { chat("ship") }
    @Test fun `chat-find`() = screen { chat("relay"); tap("Find in conversation"); type("notes", into = "Find in conversation") }
    @Test fun `composer-menu`() = screen { chat("relay"); tap("Add files") }
    @Test fun `composer-files`() = screen { chat("relay"); tap("Add files"); tap("Files"); pick(FilesApp.file("pace-notes.md")) }
    @Test fun `chat-command-menu`() = screen { chat("relay"); type("/") }
    @Test fun `chat-mention-menu`() = screen { chat("ship"); type("@") }
    @Test fun `model-panel`() = screen { chat("atlas"); tap("Model") }
    @Test fun `model-compaction`() = screen { chat("pacer"); tap("Model") }
    @Test fun `compaction-menu`() = screen(twist = { tell("pacer", SIZES) }) { chat("pacer"); tap("Model"); tap("Summarize long chats: Default · 400K") }
    @Test fun `compaction-size`() = screen(twist = { tell("pacer", SIZES) }) {
        chat("pacer"); tap("Model"); tap("Summarize long chats: Default · 400K"); tap("Set a size"); tap("Custom size…")
    }
    @Test fun `model-providers`() = screen(twist = {
        tell("atlas", """{"model": "openai/gpt-5"}""")
        answer("agentModels", MODELS)
    }) { chat("atlas"); tap("Model") }
    @Test fun `message-menu`() = screen(menu = { hold(REPLY) }) { chat("relay") }
    @Test fun `select-text`() = screen { chat("relay"); hold(REPLY); tap("Select Text") }
    @Test fun `chat-reply`() = screen { chat("relay"); hold(REPLY); tap("Reply") }
    @Test fun rewind() = screen { chat("relay"); hold("Draft the release notes for 1.4 too."); tap("Rewind to here") }
    @Test fun `chat-threads`() = screen { chat("pilot"); tap("Needs you") }
    @Test fun `chat-image`() = screen { chat("atlas"); open("weekly-pace.png, 1 KB") }
    @Test fun `file-preview`() = screen { chat("atlas"); open("weekly-totals.csv, 57 bytes") }
    @Test fun `connect-app`() = screen(twist = {
        tell("q7", """{"data": {"text": "To plan the week with you.", "author": "quill",
            "connectionRequest": {"botId": "quill", "status": "pending", "kind": "app", "title": "Calendar", "toolkit": "calendar"}}}""")
        answer("composioConnect", """{"status": "needsFields", "mode": "API_KEY", "fields": [
            {"name": "key", "label": "API key", "description": "From your calendar's settings.", "secret": true, "required": true}]}""")
    }) { chat("quill"); reach("Calendar"); tap("Connect") }
    @Test fun `artifact-failed`() = screen(twist = { refuse("readArtifact", "This artifact was deleted.") }) { chat("atlas"); open("Weekly pace report") }
    @Test fun artifact() = screen { chat("atlas"); open("Weekly pace report") }
    @Test fun `call-conversation`() = screen { chat("quill"); open("Voice call · 01:36") }
    @Test fun `chat-call`() = screen {
        chat("relay")
        // A call without its audio.
        accounts.store(computers[0].id)?.mutableState?.update { it.copy(voice = VoiceCallViewState("call-1", "relay", CALL, notice = "Relay is still working.")) }
        settle()
    }
    @Test fun `chat-carried`() = screen { chat("quill"); open("Context handed off") }
    @Test fun handoff() = screen { chat("quill"); open("Edit what it carries") }

    /** Opens what a message further up holds. */
    private fun StoryApp.open(label: String) {
        reach(label)
        tap(label)
    }

    private companion object {
        const val DETAILS = "Show thinking details"
        const val LONG = "Added weeklyTotals to group run distance and time by ISO week.\\n\\nReviewer found no blockers. An invalid-date guard is being added in Ship room.\\n\\nThe notes name the New Year week fix second, since fewer runners meet it.\\n\\nNothing is tagged yet: that waits for the staging build, which Pilot is deploying now."
        const val GRANT = """{"data": {"title": "lead on laptop asks to use this computer: files, shell", "actionKind": "remoteGrant", "status": "pending",
            "author": "pacer", "detail": "Files: it can read and change files in the folders you shared.\nShell: it can run commands here.",
            "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}, {"optionId": "deny", "name": "Decline", "kind": "reject_once"}]}}"""
        const val SIZES = """{"compactionTokens": {"min": 100000, "max": 900000, "step": 10000, "presets": [200000, 400000, 600000]}, "agentCompactSize": 400000}"""
        const val MODELS = """{"models": [
            {"id": "openai/gpt-5", "name": "OpenAI/GPT-5", "group": {"name": "OpenAI", "model": "GPT-5", "label": "GPT-5"}},
            {"id": "openai/gpt-5-mini", "name": "OpenAI/GPT-5 mini", "group": {"name": "OpenAI", "model": "GPT-5 mini", "label": "GPT-5 mini"}},
            {"id": "google/gemini-3", "name": "Google/Gemini 3", "group": {"name": "Google", "model": "Gemini 3", "label": "Gemini 3"}}]}"""
        const val DOMAIN = """{"data": {"title": "Connect to api.example.com", "toolKind": "fetch", "cwd": "/Users/demo/code/pace", "status": "pending", "author": "pacer",
            "network": {"host": "api.example.com", "bot": "Pacer"}, "options": [{"optionId": "allow", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "always", "name": "Always allow", "kind": "allow_always"}, {"optionId": "deny", "name": "Deny", "kind": "reject_once"}]}}"""
        val CALL = VoiceState(VoicePhase.Listening, level = 0.6f, provider = VoiceProvider.OpenAI, searchResult = CallSearchResult("", "The race starts at nine on Sunday."))
        const val REPLY = "Pace now shows your weekly distance and time totals."
    }
}
