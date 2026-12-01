package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

/**
 * The agent settings of a bot's default project (`CLAUDE.md`, `AGENTS.md`, `.mcp.json`…) and whether its chat uses them
 * (`docs/features/project-agent-settings.md`, the same on the iPhone). Null on a bot without a default project, one whose
 * project has no agent config, and from an older host.
 */
@Serializable
data class ProjectSettings(
    val project: String,
    val state: ProjectSettingsState = ProjectSettingsState.Unknown,
    val files: List<ProjectSettingsFile> = emptyList(),
) {
    /** The switch: on only while the host says so. */
    val on: Boolean get() = state == ProjectSettingsState.On
}

/** One agent file of the project and how the bot's folder uses it. */
@Serializable
data class ProjectSettingsFile(
    val path: String,
    /** The agent it's for, a backend id (`claude`, `codex`…). */
    val agent: String = "",
    val status: ProjectSettingsFileStatus = ProjectSettingsFileStatus.Unknown,
    /** Where it is linked instead, when the bot's own file comes first (layered). */
    val at: String? = null,
    /** `.mcp.json`'s servers. */
    val servers: List<ProjectServer>? = null,
    /** Why `.mcp.json` couldn't be read. */
    val error: String? = null,
) {
    /** The phrase its status shows, to look up; null for a status this app doesn't know. */
    val statusTitle: String? get() = when (status) {
        ProjectSettingsFileStatus.Linked -> "Linked"
        ProjectSettingsFileStatus.Layered -> "Under the bot's own"
        ProjectSettingsFileStatus.Kept -> "Not used: the bot has its own"
        ProjectSettingsFileStatus.Untrusted -> "Codex doesn't trust this project yet"
        ProjectSettingsFileStatus.Failed -> "Couldn't link it"
        ProjectSettingsFileStatus.Unknown -> null
    }

    /** The line under its status that says how to fix it; only where the user has something to do. */
    val fix: String? get() =
        if (status == ProjectSettingsFileStatus.Untrusted) "Open the project once with Codex and trust it; Codync then trusts the bot's folder too." else null
}

/** A server of the project's `.mcp.json`; [runsAs] is the name it runs under in the bot, when that had to change. */
@Serializable
data class ProjectServer(
    val name: String,
    @SerialName("as") val runsAs: String? = null,
) {
    /** Whether it runs under another name than the project gives it. */
    val renamed: Boolean get() = runsAs != null && runsAs != name
}

@Serializable(with = ProjectSettingsStateSerializer::class)
enum class ProjectSettingsState(val wire: String) { Ask("ask"), On("on"), Off("off"), Unknown("unknown") }

@Serializable(with = ProjectSettingsFileStatusSerializer::class)
enum class ProjectSettingsFileStatus(val wire: String) {
    Linked("linked"), Layered("layered"), Kept("kept"), Untrusted("untrusted"), Failed("failed"), Unknown("unknown")
}

/** A state a newer host adds reads as unknown (no offer, the switch off), rather than losing the bot. */
internal object ProjectSettingsStateSerializer : KSerializer<ProjectSettingsState> {
    override val descriptor = PrimitiveSerialDescriptor("ProjectSettingsState", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: ProjectSettingsState) = encoder.encodeString(value.wire)
    override fun deserialize(decoder: Decoder): ProjectSettingsState {
        val wire = decoder.decodeString()
        return ProjectSettingsState.entries.firstOrNull { it.wire == wire } ?: ProjectSettingsState.Unknown
    }
}

/** A status a newer host adds reads as unknown (the file shows without one), rather than losing the bot. */
internal object ProjectSettingsFileStatusSerializer : KSerializer<ProjectSettingsFileStatus> {
    override val descriptor = PrimitiveSerialDescriptor("ProjectSettingsFileStatus", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: ProjectSettingsFileStatus) = encoder.encodeString(value.wire)
    override fun deserialize(decoder: Decoder): ProjectSettingsFileStatus {
        val wire = decoder.decodeString()
        return ProjectSettingsFileStatus.entries.firstOrNull { it.wire == wire } ?: ProjectSettingsFileStatus.Unknown
    }
}

/** The project an offer notice asks about (`projectSettings` on the entry); null on any other entry. */
val Entry.projectSettingsProject: String? get() = if (kind == "notice") data.text("projectSettings") else null

/** How an offer was answered (`projectSettingsAnswer`: `on` | `off`); null while unanswered. */
val Entry.projectSettingsAnswer: String? get() = data.text("projectSettingsAnswer")

/** What an offer notice shows under its text. */
enum class ProjectSettingsOffer(val caption: String?) {
    /** Use project settings and Not now. */
    Ask(null),
    Using("Using the project's agent settings"),
    NotUsing("Not using the project's agent settings"),
}

/**
 * What [entry], an offer notice, shows under its text for [bot] (its chat's bot): the two actions while the bot still asks
 * about that same project and the notice has no answer, the answer once it has one; null for anything else (an entry
 * that isn't an offer, or one the bot no longer asks about: answered in settings, or another default project), which
 * shows only its text.
 */
fun projectSettingsOffer(entry: Entry, bot: Bot?): ProjectSettingsOffer? {
    val project = entry.projectSettingsProject ?: return null
    return when (entry.projectSettingsAnswer) {
        "on" -> ProjectSettingsOffer.Using
        "off" -> ProjectSettingsOffer.NotUsing
        null -> ProjectSettingsOffer.Ask.takeIf {
            val settings = bot?.projectSettings
            settings != null && settings.project == project && settings.state == ProjectSettingsState.Ask
        }
        else -> null
    }
}
