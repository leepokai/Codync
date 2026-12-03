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
    /** What kind of file it is, for its group; unknown from an older host (the *Files* group). */
    val category: ProjectSettingsCategory = ProjectSettingsCategory.Unknown,
    /** What it shows as inside its group (`animate` for `.claude/skills/animate`); null from an older host. */
    val name: String? = null,
    val status: ProjectSettingsFileStatus = ProjectSettingsFileStatus.Unknown,
    /** Where it is linked instead, when the bot's own file comes first (layered). */
    val at: String? = null,
    /** `.mcp.json`'s servers. */
    val servers: List<ProjectServer>? = null,
    /** Why `.mcp.json` couldn't be read. */
    val error: String? = null,
) {
    /** What its row shows: its [name], or its path from an older host. */
    val displayName: String get() = name ?: path

    /** Whether the user has something to look at: not used, not trusted, not linked, or unreadable. */
    val hasProblem: Boolean get() = error != null || status.isProblem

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
    Linked("linked"), Layered("layered"), Kept("kept"), Untrusted("untrusted"), Failed("failed"), Unknown("unknown");

    /** Not used as the project has it: not used, not trusted, or not linked. */
    val isProblem: Boolean get() = this == Kept || this == Untrusted || this == Failed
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

/** What kind of agent file it is; the declaration order is the order its groups show in, unknown (*Files*) last. */
@Serializable(with = ProjectSettingsCategorySerializer::class)
enum class ProjectSettingsCategory(val wire: String, val title: String) {
    Instructions("instructions", "Instructions"),
    Settings("settings", "Settings"),
    Mcp("mcp", "MCP servers"),
    Skills("skills", "Skills"),
    Agents("agents", "Subagents"),
    Commands("commands", "Commands"),
    Rules("rules", "Rules"),
    Unknown("unknown", "Files"),
}

/** A category a newer host adds reads as unknown (the *Files* group), rather than losing the bot. */
internal object ProjectSettingsCategorySerializer : KSerializer<ProjectSettingsCategory> {
    override val descriptor = PrimitiveSerialDescriptor("ProjectSettingsCategory", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: ProjectSettingsCategory) = encoder.encodeString(value.wire)
    override fun deserialize(decoder: Decoder): ProjectSettingsCategory {
        val wire = decoder.decodeString()
        return ProjectSettingsCategory.entries.firstOrNull { it.wire == wire } ?: ProjectSettingsCategory.Unknown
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

/**
 * One foldable group of the project's agent files: one agent's files of one [category]
 * (`docs/features/project-agent-settings.md`, Clients → Groups; the same on every client).
 */
data class ProjectSettingsGroup(
    val agent: String,
    val category: ProjectSettingsCategory,
    val files: List<ProjectSettingsFile>,
) {
    /** Stable across updates and filtering: what the user's own fold is kept under. */
    val id: String get() = "$agent:${category.wire}"

    /** Whether a file needs a look; such a group starts open and its summary shows in the attention color. */
    val hasProblem: Boolean get() = files.any { it.hasProblem }

    /** How many files have each status ([statusSummary]). */
    val summary: List<Pair<String, Int>> get() = files.statusSummary()
}

/** The statuses a summary counts, in the order it shows them, each with its phrase. */
private val summaryPhrases = listOf(
    ProjectSettingsFileStatus.Linked to "{count} linked",
    ProjectSettingsFileStatus.Layered to "{count} under the bot's own",
    ProjectSettingsFileStatus.Kept to "{count} not used",
    ProjectSettingsFileStatus.Untrusted to "{count} not trusted",
    ProjectSettingsFileStatus.Failed to "{count} couldn't link",
)

/** How many of these files have each status, most problematic last, as its phrase (to look up, `{count}` filled in) and
 *  the count; only statuses that occur, an unknown one never. A group's summary, or a folded agent's. */
fun List<ProjectSettingsFile>.statusSummary(): List<Pair<String, Int>> =
    summaryPhrases.map { (status, phrase) -> phrase to count { it.status == status } }.filter { it.second > 0 }

/** Past this many files the card offers a filter. */
private const val SEARCHABLE_PAST = 6

/** Whether the card shows *Filter files*. */
val ProjectSettings.searchable: Boolean get() = files.size > SEARCHABLE_PAST

/**
 * The files grouped by agent (in the order the host lists them), then by category in its fixed order; with [filter],
 * only the files whose name or path contains it (case-insensitively), and no group left empty.
 */
fun ProjectSettings.groups(filter: String = ""): List<ProjectSettingsGroup> {
    val query = filter.trim()
    val shown = if (query.isEmpty()) files else files.filter {
        it.displayName.contains(query, ignoreCase = true) || it.path.contains(query, ignoreCase = true)
    }
    return shown.groupBy { it.agent }.flatMap { (agent, ofAgent) ->
        ofAgent.groupBy { it.category }.toSortedMap().map { (category, inGroup) -> ProjectSettingsGroup(agent, category, inGroup) }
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
