package com.codync.android.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive

/**
 * One of the computer's installs (host/src/agent/term/setups.rs, CodyncKit `AgentSetup`): an agent's install, or Codync's
 * Node.js, runs on the computer on its own, so the app shows where it stands beside the agent and attaches to its
 * terminal when opened. [backend] is empty for Node.js, which belongs to the computer; [step] is `install` or `node`;
 * [term] the terminal to attach to; [command] what it runs, for the user to read.
 */
data class AgentSetup(val backend: String, val step: String, val term: String, val command: String = "", val state: State, val code: Int? = null) {
    enum class State(val wire: String) { Running("running"), NeedsInput("needsInput"), Done("done"), Failed("failed") }

    /** Still going: running, or stopped at a question. */
    val isLive: Boolean get() = state == State.Running || state == State.NeedsInput

    /** Its state as the agent's card and step rows say it; null once it is neither going nor failed. */
    val statusPhrase: String? get() = when (state) {
        State.Running -> "Installing…"
        State.NeedsInput -> "Needs your input"
        State.Failed -> "Couldn't install"
        State.Done -> null
    }

    /**
     * An install sheet opens on it: it still goes, or it failed (its log and Try again). A finished run makes way for a new
     * one, since the agent was opened to install it again.
     */
    val opensSheet: Boolean get() = isLive || state == State.Failed

    companion object {
        /** The steps an install sheet follows; a sign-in has its own terminal. */
        private val STEPS = setOf("install", "node")

        /** One item, or null when this app can't read it (a newer step or state). */
        fun decode(value: JsonElement): AgentSetup? = runCatching {
            val item = value as? JsonObject ?: return null
            val step = item.text("step")?.takeIf { it in STEPS } ?: return null
            val state = item.text("state")?.let { wire -> State.entries.firstOrNull { it.wire == wire } } ?: return null
            AgentSetup(requireNotNull(item.text("backend")), step, requireNotNull(item.text("term")), item.text("command").orEmpty(), state,
                item["code"]?.takeUnless { it == JsonNull }?.jsonPrimitive?.intOrNull)
        }.getOrNull()

        /** The `agentSetups` of a hello, or the `setups` of an `agentSetups` event; what this app can't read is left out. */
        fun list(value: JsonElement?): List<AgentSetup> = (value as? JsonArray)?.mapNotNull(::decode).orEmpty()
    }
}

/** The latest run of [step] for [backend] (none for Node.js), if the computer has one. */
fun List<AgentSetup>.latest(step: String, backend: String): AgentSetup? {
    val id = if (step == "node") "" else backend
    return lastOrNull { it.step == step && it.backend == id }
}

/** Runs that just ended or wait for the user: each one that changed into such a state since [previous]. */
fun List<AgentSetup>.noticed(previous: List<AgentSetup>): List<AgentSetup> =
    filter { s -> s.state != AgentSetup.State.Running && previous.firstOrNull { it.term == s.term }?.state != s.state }

/**
 * What the install sheet says: one phase from what the computer and the terminal told the app (CodyncKit `InstallPhase`,
 * the desktop's `shared/install-phase.ts`).
 */
enum class InstallPhase {
    Preparing, Installing, NeedsInput, Done, Failed;

    val isLive: Boolean get() = this == Preparing || this == Installing || this == NeedsInput

    /** The status line's title and the sentence under it, as catalog phrases (`{name}`, `{computer}`, `{code}`). */
    fun texts(code: Int?): Pair<String, String> = when (this) {
        Preparing -> "Preparing…" to "Getting the installer ready on {computer}."
        Installing -> "Installing…" to "It keeps going on {computer} if you close this."
        NeedsInput -> "Needs your input" to "The installer is asking something. Answer it in Details."
        Done -> "Installed" to "{name} is ready on {computer}."
        Failed -> "Couldn't install" to if (code != null && code != 0) "It stopped with error {code}. The log is in Details." else "It stopped. The log is in Details."
    }

    companion object {
        /**
         * [error]: it couldn't start or the terminal is gone; [exitCode]: how it ended; [state]: the computer's word on it;
         * [printed]: the installer printed something past its command line.
         */
        fun of(error: String?, exitCode: Int?, state: AgentSetup.State?, printed: Boolean): InstallPhase = when {
            error != null -> Failed
            exitCode != null -> if (exitCode == 0) Done else Failed
            state == AgentSetup.State.NeedsInput -> NeedsInput
            state == AgentSetup.State.Done -> Done
            state == AgentSetup.State.Failed -> Failed
            else -> if (printed) Installing else Preparing
        }
    }
}

/** Terminal output read as text: escapes (colors, cursor moves, titles) taken out. */
object TermText {
    private val escapes = Regex("\\x1b\\[[0-9;?]*[ -/]*[@-~]|\\x1b\\][^\\x07\\x1b]*(?:\\x07|\\x1b\\\\)|\\x1b[()][0-9A-Za-z]|\\x1b[=>]")

    fun plain(raw: String): String = escapes.replace(raw, "")
        // A carriage return draws the line again from its start: keep what is drawn last.
        .split('\n').joinToString("\n") { line -> line.split('\r').lastOrNull { it.isNotBlank() }.orEmpty() }
        .trim()

    /** The last line with words on it, besides the `$ command` an install starts with: a spinner's frame says nothing. */
    fun lastLine(raw: String): String = plain(raw).split('\n').map { it.trim() }
        .lastOrNull { line -> !line.startsWith("\$ ") && line.any(Char::isLetter) }.orEmpty()
}
