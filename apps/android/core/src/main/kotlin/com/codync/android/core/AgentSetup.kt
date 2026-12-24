package com.codync.android.core

import java.io.IOException
import java.util.Base64
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.*
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.*
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource

@Serializable data class AgentBackend(val id: String, val name: String, val installed: Boolean = false,
    val available: Boolean = false, val description: String? = null, val installHint: String = "",
    val signedIn: Boolean? = null, val canInstall: Boolean = false, val curated: Boolean = false,
    val registry: String? = null, val node: String? = null,
    /** Its cheapest model, an alias the agent moves to its newest release (Claude's `haiku`); null where it has none. */
    val cheapest: String? = null,
    /** Its login profiles beside the default one (null from older hosts: the feature hides). */
    val loginProfiles: List<LoginProfile>? = null,
    /** The default login profile: the login the computer already has, as the user named it and who it signs in. */
    val defaultLoginProfile: DefaultLoginProfile? = null,
    /**
     * How an `account` login profile signs in: `terminal` (its CLI, in a setup terminal) or `browser` (the agent itself, in a
     * browser on the computer). Null: the agent keeps one sign-in of its own, so only API key profiles can be added.
     */
    val loginProfileSignIn: String? = null,
    /** The variable names its API key usually goes in, to start an API key profile's form with. */
    val loginKeys: List<String> = emptyList(),
    /** True when the host lists this agent's MCP servers per login (`agentMcp`). False on older hosts. */
    val agentMcp: Boolean = false,
    /** Offered for new picks on this computer (`setAgentEnabled`). True from older hosts, which offer every agent. */
    val enabled: Boolean = true,
    /** Codync installed part of this agent itself and can uninstall it (`uninstallAgent`). False on older hosts. */
    val uninstallable: Boolean = false,
    /** Whether the computer's own login of it is there to run on (`hasDefaultLogin`); null from older hosts. */
    val defaultLogin: Boolean? = null) {
    /** Offered for new picks: a host that doesn't say (an older one) offers every agent. */
    val isEnabled: Boolean get() = enabled
    /** Codync can uninstall what it installed for this agent on this computer. */
    val canUninstall: Boolean get() = uninstallable
    /** Whether the default login (the one the computer already has) is there to run on, so the agent pickers list it:
     *  the host says; an older one doesn't, so any not known to be signed out is. */
    val hasDefaultLogin: Boolean get() = defaultLogin ?: (signedIn != false)
    /** Runs on Node.js and the computer has none yet. */
    val needsNode: Boolean get() = node == "missing"
    /** The agent as the Agent pickers name it: one that can't run here says why, as its card under Extensions does. */
    val pickerName: String get() = when {
        available -> name
        !installed && curated -> "$name (not installed)"
        needsNode -> "$name (needs Node.js)"
        installed -> "$name (can't run yet)"
        else -> "$name (not installed)"
    }
    /** Its login profiles sign in through the agent, in a browser on the computer: no terminal opens. */
    val signsInBrowser: Boolean get() = loginProfileSignIn == "browser"
}
/** What a [LoginProfile] is: the agent's own sign-in, in a folder of the profile's, or environment variables the host keeps. */
@Serializable(LoginProfileKindSerializer::class)
enum class LoginProfileKind(val wire: String) { Account("account"), ApiKey("apiKey") }
/** A kind a newer host adds reads as an account (as on iOS), so the agent list still decodes. */
internal object LoginProfileKindSerializer : KSerializer<LoginProfileKind> {
    override val descriptor = PrimitiveSerialDescriptor("LoginProfileKind", PrimitiveKind.STRING)
    override fun deserialize(decoder: Decoder): LoginProfileKind =
        decoder.decodeString().let { wire -> LoginProfileKind.entries.firstOrNull { it.wire == wire } ?: LoginProfileKind.Account }
    override fun serialize(encoder: Encoder, value: LoginProfileKind) = encoder.encodeString(value.wire)
}
/**
 * One more login to an agent, beside the one the computer already has. An API key profile's variable names are [vars];
 * their values never leave the host. [name]: what to call it (the user's [label], else who it signs in, once it has);
 * [email]: who it signs in.
 */
@Serializable data class LoginProfile(val id: String, val name: String? = null, val signedIn: Boolean = false,
    val label: String? = null, val email: String? = null, val kind: LoginProfileKind = LoginProfileKind.Account,
    val vars: List<String> = emptyList())
/** The login the computer already has, named like a [LoginProfile]. */
@Serializable data class DefaultLoginProfile(val name: String? = null, val label: String? = null, val email: String? = null)
/** The login profiles a bot on this agent can pick: the signed-in ones, and the bot's [own] even when it isn't (so its row shows it). */
fun AgentBackend.loginProfileChoices(own: String?): List<LoginProfile> = loginProfiles.orEmpty().filter { it.signedIn || it.id == own }

/** One variable in an API key profile's form. [saved]: the profile has it already (type to replace); [named]: its name is given, not typed. */
data class KeyRow(val name: String = "", val value: String = "", val saved: Boolean = false, val named: Boolean = saved)
/** The rows the form opens with: the profile's variables, else the agent's usual ones, else one to name. */
fun AgentBackend.keyRows(profile: LoginProfile): List<KeyRow> =
    profile.vars.map { KeyRow(it, saved = true) }.ifEmpty { loginKeys.map { KeyRow(it, named = true) } }.ifEmpty { listOf(KeyRow()) }
/** What Save sends: each typed value under its name, and "" for each of [removed] (a saved variable taken off). */
fun List<KeyRow>.keysToSave(removed: Collection<String> = emptyList()): Map<String, String> =
    removed.associateWith { "" } + filter { it.name.isNotBlank() && it.value.isNotEmpty() }.associate { it.name.trim() to it.value }
@Serializable data class AgentAuth(val signedIn: Boolean? = null, val detail: String? = null,
    val methods: List<AgentAuthMethod> = emptyList(), val savedEnv: List<String> = emptyList(), val login: Boolean = false)
@Serializable data class AgentAuthMethod(val id: String, val name: String, val description: String? = null,
    val kind: String? = null, val vars: List<AgentAuthVar> = emptyList(), val link: String? = null) {
    fun complete(values: Map<String, String>, saved: List<String>): Boolean = vars.all {
        it.optional || values[it.name]?.isNotBlank() == true || it.name in saved
    }
}
@Serializable data class AgentAuthVar(val name: String, val label: String, val secret: Boolean = true, val optional: Boolean = false)

sealed interface TerminalEvent {
    data class Output(val bytes: ByteArray) : TerminalEvent
    data class Exit(val code: Int) : TerminalEvent
    companion object {
        fun decode(event: JsonObject): TerminalEvent = when (event.text("type")) {
            "output" -> {
                val encoded = requireNotNull(event.text("data"))
                require(encoded.length <= 350_000) { "Terminal output is too large." }
                val bytes = Base64.getDecoder().decode(encoded)
                require(bytes.size <= 256 * 1024) { "Terminal output is too large." }
                Output(bytes)
            }
            "exit" -> Exit(requireNotNull(event["code"]?.jsonPrimitive?.intOrNull))
            else -> throw IOException("Unknown terminal event.")
        }
    }
}

interface SetupTerminalTransport {
    suspend fun setup(cols: Int, rows: Int): String
    /** Waits until the app is in front and the computer is reachable. */
    suspend fun awaitActive() {}
    /** The computer is reachable right now: only a failure while it is counts toward giving up. */
    fun reachable(): Boolean = true
    fun output(term: String): Flow<TerminalEvent>
    suspend fun input(term: String, bytes: ByteArray)
    suspend fun resize(term: String, cols: Int, rows: Int)
    suspend fun close(term: String)
}
interface TerminalSink {
    suspend fun write(bytes: ByteArray)
    fun reset()
    fun input(enabled: Boolean)
}
/** Why a setup terminal gave up (analytics `setup_terminal_failed`). */
enum class SetupTerminalFailure(val wire: String) {
    /** It didn't start and the computer didn't answer. */
    Start("start"),
    /** The computer answered the start with a refusal. */
    Refused("refused"),
    /** The computer's Codync is too old for this start (an unknown method or step, or a channel too old to name its version). */
    OutdatedHost("outdated_host"),
    Reconnect("reconnect"), Gone("gone"), Input("input");
    companion object {
        /** Why a start failed (iOS `SetupTerminalFailure.start(after:)`). */
        fun ofStart(error: Throwable): SetupTerminalFailure = when {
            error !is HostError -> Start
            error.status == 404 || error.message.startsWith("`step` is") -> OutdatedHost
            // Only a host too old to name its version asks for its own update, whatever this app is.
            error is VersionRefused && error.refusal.mismatch("") is VersionMismatch.UpdateHost -> OutdatedHost
            else -> Refused
        }
    }
}
/**
 * How long a setup terminal keeps reattaching (iOS `ReconnectBudget`): it gives up only once its failed attempts have taken
 * [limit] while the computer was reachable. Time away (the app in the background, the computer offline) never counts, any
 * output starts it over, and one attempt counts for [perAttempt] at most: a stream that stayed open for minutes and then
 * dropped is one failure, not minutes of them.
 */
class ReconnectBudget(private val limit: Duration = 30.seconds, private val perAttempt: Duration = 5.seconds) {
    private var spent = Duration.ZERO
    fun reset() { spent = Duration.ZERO }
    /** One failed attempt that took [elapsed] (with its wait before the next); true once it is time to give up. */
    fun failed(elapsed: Duration, reachable: Boolean): Boolean {
        if (reachable) spent += minOf(elapsed, perAttempt)
        return spent >= limit
    }
}
/**
 * [link]: the sign-in link the output printed last, for Copy link. [term]: the terminal it attached to, once the computer
 * answered. [latest]: what it printed last, for a one-line status; empty until it printed anything past its command line.
 */
data class SetupTerminalState(val starting: Boolean = true, val connected: Boolean = false,
    val exitCode: Int? = null, val error: String? = null, val failure: SetupTerminalFailure? = null, val link: String? = null,
    val term: String? = null, val latest: String = "")

/**
 * Screen ownership and account ownership are separate: leaving closes the PTY, rotation replays it. [keepsRunning]: an
 * install, which runs on the computer on its own, so leaving only stops watching it (its Stop closes it on purpose).
 */
class SetupTerminalSession(parent: CoroutineScope, private val transport: SetupTerminalTransport, private val keepsRunning: Boolean = false,
    private val clock: TimeSource = TimeSource.Monotonic) {
    private val retryDelay = 1.seconds
    private val job = SupervisorJob(parent.coroutineContext[Job])
    private val scope = CoroutineScope(parent.coroutineContext + job)
    private val mutableState = MutableStateFlow(SetupTerminalState())
    val state = mutableState.asStateFlow()
    private val started = CompletableDeferred<String>()
    private var term: String? = null
    private var size = 80 to 24
    private var sentSize = size
    private var closed = false
    /** Stop was asked for: the run ends even when it is an install, which otherwise runs on. */
    private var stopRequested = false
    private var inputFailed = false
    private var queuedBytes = 0
    private val commands = Channel<ByteArray?>(64) // null asks the one ordered sender to synchronize size.
    private var outputJob: Job? = null
    private var inputJob: Job? = null
    private var sink: TerminalSink? = null
    /** The latest output, read for the state's `link`. */
    private var recent = ""
    private val startJob = scope.launch {
        try {
            val initial = size
            val id = transport.setup(initial.first, initial.second)
            term = id; sentSize = initial
            if (closed) return@launch
            mutableState.update { it.copy(starting = false, term = id) }
            started.complete(id)
            commands.trySend(null)
            inputJob = scope.launch {
                try {
                    for (bytes in commands) {
                        // While the app is away its connection is down: keys and sizes wait for it to come back.
                        transport.awaitActive()
                        if (size != sentSize) {
                            val next = size
                            // Not sent: the next reattach sends it again.
                            try { transport.resize(id, next.first, next.second); sentSize = next }
                            catch (cancelled: CancellationException) { throw cancelled } catch (_: Exception) {}
                        }
                        if (bytes != null) {
                            try { transport.input(id, bytes) } finally { queuedBytes -= bytes.size; bytes.fill(0) }
                        }
                    }
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { failInput("Terminal input wasn't confirmed. Leave this terminal and check the computer before starting again.", SetupTerminalFailure.Input) }
            }
            // Account retirement also owns cleanup, before its channel is removed.
            awaitCancellation()
        } catch (cancelled: CancellationException) { started.cancel(); throw cancelled }
        catch (error: Exception) {
            started.completeExceptionally(IOException("Couldn't start agent setup. Check the computer and try again."))
            mutableState.update { it.copy(starting = false, error = "Couldn't start agent setup. Check the computer and try again.",
                failure = SetupTerminalFailure.ofStart(error)) }
        } finally {
            job.cancel()
            commands.close()
            while (true) { val remaining = commands.tryReceive(); if (remaining.isFailure) break; remaining.getOrNull()?.fill(0) }
            if (!keepsRunning || stopRequested) term?.let { closeRemote(it) }
        }
    }

    fun attach(target: TerminalSink) {
        sink?.input(false); outputJob?.cancel(); sink = target
        outputJob = scope.launch {
            val id = try { started.await() } catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { return@launch }
            val budget = ReconnectBudget()
            while (!closed) {
                transport.awaitActive()
                val attempt = clock.markNow()
                try {
                    target.reset(); recent = ""; target.input(!inputFailed && state.value.exitCode == null)
                    // A size that didn't reach the computer while it was away goes now.
                    commands.trySend(null)
                    mutableState.update { it.copy(connected = true, error = if (inputFailed) it.error else null) }
                    transport.output(id).collect { event ->
                        budget.reset()
                        when (event) {
                            is TerminalEvent.Output -> { target.write(event.bytes); read(event.bytes) }
                            is TerminalEvent.Exit -> { target.input(false); mutableState.update { it.copy(exitCode = event.code, connected = false) } }
                        }
                    }
                    if (state.value.exitCode != null) return@launch
                    // Ended with no exit code: the connection under it changed (the app left, a new route). Not a failure.
                    target.input(false); mutableState.update { it.copy(connected = false) }
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (error: Exception) {
                    target.input(false); mutableState.update { it.copy(connected = false) }
                    val gone = error is HostError && error.status == 404
                    if (gone || budget.failed(attempt.elapsedNow() + retryDelay, transport.reachable())) {
                        mutableState.update { it.copy(error = "This setup terminal is unavailable. Go back and check the agent again.",
                            failure = if (gone) SetupTerminalFailure.Gone else SetupTerminalFailure.Reconnect) }
                        return@launch
                    }
                }
                delay(retryDelay)
            }
        }
    }
    private fun read(bytes: ByteArray) {
        recent = (recent + bytes.toString(Charsets.UTF_8)).takeLast(32_000)
        SignInLink.find(recent)?.let { link -> if (link != state.value.link) mutableState.update { it.copy(link = link) } }
        val line = TermText.lastLine(recent)
        if (line != state.value.latest) mutableState.update { it.copy(latest = line) }
    }
    /** Everything it printed (the latest 32 000 characters), as plain text: Copy log. */
    fun plainLog(): String = TermText.plain(recent)
    /** What the user copied (a sign-in code), typed into the terminal. */
    fun paste(text: String) { if (text.isNotEmpty()) type(text.toByteArray()) }
    fun detach(target: TerminalSink) { if (sink === target) { target.input(false); sink = null; outputJob?.cancel(); outputJob = null } }
    fun type(bytes: ByteArray) {
        if (bytes.isEmpty()) return
        if (closed || inputFailed || !state.value.connected || state.value.exitCode != null) { bytes.fill(0); return }
        if (bytes.size > 64 * 1024 || queuedBytes + bytes.size > 256 * 1024) {
            bytes.fill(0); failInput("Terminal input filled its queue. Leave this terminal and check the computer before starting again.", SetupTerminalFailure.Input)
            return
        }
        queuedBytes += bytes.size
        if (commands.trySend(bytes).isFailure) {
            queuedBytes -= bytes.size; bytes.fill(0)
            failInput("Terminal input filled its queue. Leave this terminal and check the computer before starting again.", SetupTerminalFailure.Input)
        }
    }
    private fun failInput(message: String, failure: SetupTerminalFailure) {
        inputFailed = true; sink?.input(false); inputJob?.cancel(); commands.close(); mutableState.update { it.copy(error = message, failure = failure) }
    }
    fun resized(cols: Int, rows: Int) { size = cols.coerceIn(20, 500) to rows.coerceIn(4, 500); commands.trySend(null) }
    fun close() {
        if (closed) return
        closed = true; sink?.input(false); sink = null; outputJob?.cancel(); inputJob?.cancel(); commands.close()
        mutableState.update { it.copy(connected = false) }
        // A setup reply can arrive after Back. Keep waiting for its ID so we can close that PTY.
        if (term != null) startJob.cancel()
    }
    /** Stop: ends the run, now or as soon as the computer says which it is. */
    fun stop() {
        stopRequested = true
        close()
    }
    suspend fun closeAndJoin() { close(); startJob.cancelAndJoin(); job.cancelAndJoin() }
    private suspend fun closeRemote(id: String) = withContext(NonCancellable) {
        withTimeoutOrNull(2_000) { try { transport.close(id) } catch (_: Exception) {} }
    }
}
