package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonObject

/**
 * A bot's sandbox (`docs/features/codync-sandbox.md`, the same on the iPhone): what the user chose, what holds it now and
 * what it may change. Only `setBotSandbox` changes it. Null for a group, and from an older host.
 */
@Serializable
data class BotSandbox(
    /** The user's choice, off or Codync's, kept while the agent's own sandbox takes its place. */
    val hold: Holder = Holder.Off,
    /** Threads outside apps start on it, at a level below Allow, run isolated. */
    val isolateApps: Boolean = true,
    /** What holds it now: the agent's own whenever that is on, whatever the choice. */
    val inEffect: Holder = Holder.Off,
    /** The agent's own sandbox; null for an agent without one. */
    val own: Own? = null,
    /** Why Codync's can't be chosen for it here. */
    val unavailable: Unavailable? = null,
    /** Why it can't hold an outside app's thread on it. */
    val appsUnavailable: String? = null,
    val folders: List<Folder> = emptyList(),
    /** Where it may connect to in Codync's sandbox; null from a host that can't limit it yet. */
    val network: Network? = null,
    /** On the allowlist: what it may reach without asking (`example.com`, `*.example.com`). */
    val domains: List<String> = emptyList(),
    /** This computer's ports it may connect to where the network isn't open. */
    val localPorts: List<Int> = emptyList(),
    /** Why this computer can't limit the network. */
    val networkUnavailable: String? = null,
) {
    /** Anywhere, its model and a list (it asks about the rest), or its model alone; [label]: as the Network picker names it. */
    @Serializable
    enum class Network(val label: String) {
        @SerialName("open") Open("Anywhere"),
        @SerialName("allowlist") Allowlist("Allowlist"),
        @SerialName("modelOnly") ModelOnly("Model only"),
    }

    @Serializable
    enum class Holder {
        @SerialName("off") Off,
        @SerialName("codync") Codync,
        @SerialName("agent") Agent,
    }

    /** [state]: `on`, `off`, or `unknown` when its settings couldn't be read; [by]: what turned it on, the bot's `mode` or the
     *  agent's `settings`. */
    @Serializable
    data class Own(val state: String, val by: String? = null)

    @Serializable
    data class Unavailable(val reason: String = "", val text: String)

    /** A folder it may change in Codync's sandbox: [kind] `own` (the bot's), `project` or `added` by the user; [refused]: why the
     *  sandbox keeps it read only all the same. */
    @Serializable
    data class Folder(val path: String, val kind: String, val refused: String? = null)

    /** A phrase to look up, and what fills it once translated. */
    data class Phrase(val text: String, val values: Map<String, String> = emptyMap())

    data class Choice(val id: Holder, val label: Phrase, val caption: Phrase, val disabled: Boolean)

    /**
     * What may hold the bot, on the agent named [agent]: each choice with what it does, or why it can't be picked. The agent's
     * own is never picked here: it is on or off in the agent.
     */
    fun choices(agent: String): List<Choice> {
        val ownOn = own?.state == "on"
        val values = mapOf("agent" to agent)
        val turnOff = if (own?.by == "mode") Phrase("Change this bot's mode first: in this one, {agent}'s own sandbox is on.", values)
            else Phrase("Turn off {agent}'s own sandbox in its settings first.", values)
        val codync = when {
            ownOn && hold == Holder.Codync -> Phrase("Used again once {agent}'s own sandbox is off.", values)
            ownOn -> turnOff
            unavailable != null -> Phrase("Not available here: {reason}", mapOf("reason" to unavailable.text))
            else -> Phrase("Holds the whole agent, its edit tools and MCP servers included. It can change only the folders below.")
        }
        return listOfNotNull(
            Choice(Holder.Off, Phrase("Off"), if (ownOn) turnOff else Phrase("Can change every file your account can."), ownOn),
            Choice(Holder.Codync, Phrase("Codync sandbox"), codync, ownOn || (unavailable != null && hold != Holder.Codync)),
            own?.let { Choice(Holder.Agent, Phrase("{agent}'s own sandbox", values), ownCaption(it, values), !ownOn) },
        )
    }

    private fun ownCaption(own: Own, values: Map<String, String>) = Phrase(when {
        own.state == "on" && own.by == "mode" -> "In use, from this bot's mode. It holds the commands {agent} runs, not its MCP servers."
        own.state == "on" -> "In use, from {agent}'s settings. It usually holds only the commands it runs, not its edit tools."
        own.state == "off" -> "Off. Turn it on in {agent} to use it."
        else -> "Codync couldn't read {agent}'s settings, so it can't tell whether this is on."
    }, values)

    /** Always on while Codync's sandbox holds the bot itself. */
    val appsLocked: Boolean get() = inEffect == Holder.Codync
    val appsIsolated: Boolean get() = appsLocked || isolateApps
    val appsCaption: Phrase get() = when {
        appsLocked -> Phrase("This bot is in the Codync sandbox, so they always are too.")
        !isolateApps -> Phrase("They can read every file your account can, Codync's sign-in files included.")
        appsUnavailable != null -> Phrase("Threads at Auto ask before every action instead: {reason}", mapOf("reason" to appsUnavailable))
        else -> Phrase("At levels below Allow, they can change only their own folder.")
    }

    /** The folders the user added. */
    val added: List<String> get() = folders.filter { it.kind == "added" }.map { it.path }

    /** What its network setting means, or why this computer can't limit it. */
    val networkCaption: Phrase get() = if (networkUnavailable != null) Phrase("Not available here: {reason}", mapOf("reason" to networkUnavailable))
        else Phrase(when (network) {
            Network.Allowlist -> "Only its model and the domains below. It asks you about any other."
            Network.ModelOnly -> "Only its model. The commands it runs can't connect anywhere else."
            Network.Open, null -> "It can connect anywhere."
        })

    /** The picker can change: the computer can limit the network, or the bot is already limited and can be let go. */
    val networkPicks: Boolean get() = networkUnavailable == null || (network ?: Network.Open) != Network.Open

    companion object {
        /** A typed port the host takes (1024 to 65535); null for anything else. */
        fun typedPort(text: String): Int? = text.trim().toIntOrNull()?.takeIf { it in 1024..65_535 }
    }
}

/** A bot's `sandbox`, lenient: one this app can't read is none, never a lost bot. */
internal object BotSandboxSerializer : KSerializer<BotSandbox?> {
    private val plain = BotSandbox.serializer().nullable
    override val descriptor = plain.descriptor
    override fun serialize(encoder: Encoder, value: BotSandbox?) = plain.serialize(encoder, value)
    override fun deserialize(decoder: Decoder): BotSandbox? {
        val json = decoder as? JsonDecoder ?: return plain.deserialize(decoder)
        val fields = json.decodeJsonElement() as? JsonObject ?: return null
        return runCatching { json.json.decodeFromJsonElement(BotSandbox.serializer(), fields) }.getOrNull()
    }
}
