package com.codync.android.core

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject

@Serializable
data class BotDraft(
    val id: String? = null,
    val name: String = "",
    val description: String = "",
    val avatarColor: String = AVATAR_COLORS.random(),
    val avatarShape: String = AVATAR_SHAPES.random(),
    val backend: String = "claude",
    val command: String? = null,
    val cwd: String = "",
    val model: String? = null,
    val modelOptions: Map<String, String> = emptyMap(),
    val fastMode: Boolean? = null,
    val pinned: Boolean = false,
    val hidden: Boolean = false,
    val notify: Boolean? = null,
    /** [Bot.notificationLevel]; null, sent as null, follows each device. */
    val notificationLevel: String? = null,
    val connectors: List<String>? = null,
    /** Unset on a new bot, like [connectors]: the host turns on every installed one. */
    val skills: List<String>? = null,
    val computer: Boolean = false,
    val browser: Boolean = false,
    val manageTeam: Boolean = false,
    /** Null where the host has none (an older one), so it isn't sent. */
    val fallbacks: List<Fallback>? = null,
    val selfFallbacks: Boolean? = null,
    /** Null where the host has none, or on a new bot, so it isn't sent. */
    val offeredToNetwork: Boolean? = null,
    val reachableByAssistants: Boolean? = null,
    /** The agent mode it works in ([AgentMode], its permissions); null, sent as null, keeps the agent's default. */
    val mode: String? = AgentMode.AUTO,
    /** When Codync summarizes its chat ([Bot.compaction]); null where it doesn't, so it isn't sent. */
    val compaction: Compaction? = null,
    /** The login profile it runs on; null, sent as null, is the login the computer already has. */
    val loginProfile: String? = null,
    /** The most threads it runs at once ([Bot.maxThreads]: a new bot gets the host's default, no ceiling; [UNLIMITED_THREADS] sent as null); null where the host has none,
     *  so it isn't sent. */
    val maxThreads: Int? = null,
    /** A worktree per thread ([Bot.threadWorktrees]); null where the host has none, so it isn't sent. */
    val threadWorktrees: Boolean? = null,
    /** One thread at a time near the usage limit ([Bot.slowNearLimit]); null where the host has none, so it isn't sent. */
    val slowNearLimit: Boolean? = null,
    /** The other usage brakes' settings ([Bot.slowNearLimitPercent], [Bot.pauseNearLimit]…); null where the host has none. */
    val slowNearLimitPercent: Int? = null,
    val pauseNearLimit: Boolean? = null,
    val pauseNearLimitPercent: Int? = null,
    /** [Bot.agentMessaging]; null where the bot has no such switch, so it isn't sent. */
    val agentMessaging: Boolean? = null,
    val harnessMcp: Boolean? = null,
    /** Its limits ([Bot.limits]), all of them, by key; null where the host has none, so they aren't sent. The host merges
     *  them into the saved ones key by key. */
    val limits: Map<String, Limit>? = null,
    /** Its projects ([Bot.projects]), the default first; null where the host has none, so neither they nor [cwd] are sent. */
    val projects: List<String>? = null,
    /** Where its threads work ([Bot.worktreeMode]); null where the host has none, or on a new bot, so it isn't sent. */
    val worktreeMode: WorktreeMode? = null,
    /** Per project, the folders linked into each new worktree of it ([Bot.sharedFolders]); null where the host has none, so it isn't sent. */
    val sharedFolders: Map<String, List<String>>? = null,
    /** Thread settings' agent for its threads ([Bot.threadAgent]); null, sent as null, turns it off. */
    val threadAgent: Fallback? = null,
    /** The threads' fallbacks; null where the host has no Thread settings, so neither this nor [threadAgent] is sent. */
    val threadFallbacks: List<Fallback>? = null,
    /** The threads' permissions, Fast mode and summarizing with Thread settings on ([Bot.threadMode]…); each null, left
     *  out, follows the chat's. */
    val threadMode: String? = null,
    val threadFastMode: Boolean? = null,
    val threadCompaction: Compaction? = null,
    /** Its cache switches ([CacheSetting]: [Bot.idleCompaction], [Bot.cacheWarming]); null where it has none or its agent's own
     *  settings decide it, so it isn't sent. */
    val idleCompaction: Boolean? = null,
    val cacheWarming: Boolean? = null,
    /** Compact while idle's time (minutes) and size (tokens); null, sent as null to a host that has them, is the recommended one. */
    val idleCompactionAfter: Int? = null,
    val idleCompactionSize: Long? = null,
) {
    /** A saved bot keeps a name; only a new one goes without (the host names it after its first conversations). */
    val isValid: Boolean get() = name.isNotBlank()
    fun toggleNotifications(): BotDraft = copy(notify = !(notify ?: true))
    /** On [login] (an agent on one of its logins): a fallback on that login goes ([behind]; a login and model are in the chain
     *  once), and another agent's model starts over; the picked mode stays, which an agent that lacks it runs in its freest
     *  mode no freer than that (the host's stand-in). */
    fun withAgent(login: Login): BotDraft = when {
        login == this.login -> this
        login.backend == backend -> copy(loginProfile = login.loginProfile,
            fallbacks = fallbacks?.behind(Fallback(login.backend, model = model, loginProfile = login.loginProfile)))
        else -> copy(backend = login.backend, loginProfile = login.loginProfile, model = null, modelOptions = emptyMap(),
            fallbacks = fallbacks?.behind(Fallback(login.backend, loginProfile = login.loginProfile)))
    }
    /** Thread settings on: its threads start on the bot's own agent, model and fallbacks, for the user to change (on a custom
     *  command, which the threads' picker doesn't offer, on the first installed agent of [backends]), and from a host that
     *  has them ([options]) on the chat's permissions, Fast mode (on another agent, off) and summarizing; off: none. */
    fun withThreadSettings(on: Boolean, backends: List<AgentBackend>, options: Boolean): BotDraft {
        val threads = when {
            !on -> return copy(threadAgent = null, threadFallbacks = emptyList(), threadMode = null, threadFastMode = null, threadCompaction = null)
            backend != "custom" -> copy(threadAgent = Fallback(backend, model = model, modelOptions = modelOptions, loginProfile = loginProfile),
                threadFallbacks = fallbacks.orEmpty())
            else -> (backends.firstOrNull { it.available && it.stepLoginIds.isNotEmpty() } ?: backends.firstOrNull())
                ?.let { copy(threadAgent = it.stepOn(emptyList()), threadFallbacks = emptyList()) } ?: return this
        }
        return if (!options) threads
        else threads.copy(threadMode = mode, threadFastMode = fastMode == true && threads.threadAgent?.backend == backend, threadCompaction = compaction)
    }
    /** The cache switches its summarizing menu shows, from [bot] as the host sent them: this draft's value where the user
     *  picks it, the bot's (read only) where its agent's own settings decide. */
    fun cacheSwitches(bot: Bot?): List<CacheSwitch> = listOfNotNull(
        CacheSwitch.of(CacheSetting.IdleCompaction, idleCompaction, bot?.idleCompaction, bot?.idleCompactionFrom, bot?.idleCompactionVia),
        CacheSwitch.of(CacheSetting.Warming, cacheWarming, bot?.cacheWarming, bot?.cacheWarmingFrom))
    fun withCacheSetting(setting: CacheSetting, on: Boolean): BotDraft = when (setting) {
        CacheSetting.IdleCompaction -> copy(idleCompaction = on)
        CacheSetting.Warming -> copy(cacheWarming = on)
    }
    /** The threads' permissions as Thread settings show them: their own, else the chat's. */
    val threadModeShown: String? get() = threadMode ?: mode
    /** The threads' Fast mode as Thread settings show it: their own, else the chat's on the chat's agent. */
    val threadFastShown: Boolean get() = threadFastMode ?: (fastMode == true && threadAgent?.backend == backend)
    /** When the threads' conversations are summarized: their own, else the chat's (null where Codync doesn't). */
    val threadCompactionShown: Compaction? get() = compaction?.let { threadCompaction ?: it }
    /** Its threads on [login], as [withAgent] puts the bot on one: a threads' fallback on that login goes ([behind]). */
    fun withThreadAgent(login: Login): BotDraft = if (threadAgent?.login == login) this else {
        val head = threadAgent?.takeIf { it.backend == login.backend }?.copy(loginProfile = login.loginProfile)
            ?: Fallback(login.backend, loginProfile = login.loginProfile)
        copy(threadAgent = head, threadFallbacks = threadFallbacks?.behind(head))
    }
    /** [path] added as its last project (one it has stays where it is). */
    fun withProject(path: String): BotDraft = if (path in projects.orEmpty()) this else copy(projects = projects.orEmpty() + path)
    fun withoutProject(path: String): BotDraft = copy(projects = projects.orEmpty() - path, sharedFolders = sharedFolders?.minus(path))
    /** [path] as its default project: moved first. */
    fun withDefaultProject(path: String): BotDraft = copy(projects = listOf(path) + (projects.orEmpty() - path))
    /** The folders linked into each new worktree of [project]. */
    fun sharedFolders(project: String): List<String> = sharedFolders?.get(project).orEmpty()
    /** [name] (see [sharedFolderName]) linked into each new worktree of [project]; one it has, or one the host refuses, changes nothing. */
    fun withSharedFolder(project: String, name: String): BotDraft {
        val folder = sharedFolderName(name)?.takeIf { it !in sharedFolders(project) } ?: return this
        return copy(sharedFolders = sharedFolders.orEmpty() + (project to sharedFolders(project) + folder))
    }
    fun withoutSharedFolder(project: String, name: String): BotDraft =
        copy(sharedFolders = (sharedFolders.orEmpty() + (project to sharedFolders(project) - name)).filterValues { it.isNotEmpty() })
    /**
     * What the host should get: the typed command only on a custom agent; on the built-in agent the bot already runs
     * ([saved], null for a new bot), the bot's own command (#786); any other agent, none.
     */
    fun body(saved: Bot?): JsonObject {
        val normalized = if (backend == "custom") this else copy(command = saved?.command?.takeIf { backend == saved.backend })
        // updateBot merges a patch: null clears model, command or the connector choice, but an unset
        // switch or fallback list must stay out (the host's booleans and lists don't take null). Thread settings' agent goes
        // as null (off) only to a host that has it, and so do Compact while idle's recommended time and size.
        val fields = WireJson.encodeToJsonElement(normalized).jsonObject.filterNot { (key, value) ->
            value == JsonNull && key in UNSET || key == "notificationLevel" && value == JsonNull && saved == null || key == "threadAgent" && threadFallbacks == null ||
                value == JsonNull && key in IDLE_CHOICES && saved?.idleCompactionAdvice == null ||
                // A host with projects keeps the bot in its own folder: a project goes in [projects], never [cwd].
                key == "cwd" && projects != null }
        // No ceiling goes as null, in place of the number the draft holds for it.
        return JsonObject(if (maxThreads == UNLIMITED_THREADS) fields + ("maxThreads" to JsonNull) else fields)
    }
    /** A template carries the bot's setup, not its fallbacks or its threads' agent (they name this computer's agents): readable JSON, keys sorted as on iOS. */
    fun template(): String = TemplateJson.encodeToString(JsonObject.serializer(),
        JsonObject(body(saved = null).filterKeys { it !in TEMPLATE_SKIPS }.toSortedMap()))

    /**
     * This draft with each field it hasn't changed from [base] (the bot as the form loaded it) taken from [fresh] (the
     * bot as the host has it now), so saving the form keeps a change made elsewhere: a bot that manages the team,
     * another device. A field that differs in [sent] (the draft a save on the way carries) was edited here too, even when
     * it's back at [base] by now.
     */
    fun rebased(base: BotDraft, fresh: BotDraft, sent: BotDraft = base): BotDraft {
        val (mine, old, new, out) = listOf(this, base, fresh, sent).map { WireJson.encodeToJsonElement(it).jsonObject }
        val merged: BotDraft = WireJson.decodeFromJsonElement(JsonObject(mine.mapValues { (key, value) -> if (value == old[key] && out[key] == old[key]) new.getValue(key) else value }))
        // Limits one at a time: one changed here keeps one changed elsewhere.
        return merged.copy(limits = rebasedLimits(limits, base.limits, fresh.limits, sent.limits))
    }

    companion object {
        /** A new bot starts with a random face, like iOS. */
        val AVATAR_COLORS = listOf("black", "brown", "red", "orange", "yellow", "green", "cyan", "blue", "violet", "magenta", "gray")
        private val UNSET = setOf("fastMode", "notify", "fallbacks", "selfFallbacks", "offeredToNetwork", "reachableByAssistants", "compaction", "idleCompaction", "cacheWarming", "maxThreads", "threadWorktrees", "slowNearLimit", "slowNearLimitPercent", "pauseNearLimit", "pauseNearLimitPercent", "agentMessaging", "harnessMcp", "limits", "threadFallbacks", "projects", "worktreeMode", "sharedFolders", "threadMode", "threadFastMode", "threadCompaction")
        private val IDLE_CHOICES = setOf("idleCompactionAfter", "idleCompactionSize")
        /** Who reaches a bot and the login profile it runs on belong to its computer, not its setup. */
        private val TEMPLATE_SKIPS =
            setOf("id", "pinned", "hidden", "loginProfile", "fallbacks", "selfFallbacks", "offeredToNetwork", "reachableByAssistants",
                "threadAgent", "threadFallbacks", "threadMode", "threadFastMode", "threadCompaction")
        @OptIn(ExperimentalSerializationApi::class)
        private val TemplateJson = Json { prettyPrint = true; prettyPrintIndent = "  " }
        val AVATAR_SHAPES = listOf("blob", "pebble", "squircle", "tablet", "wedge", "hex", "cloud", "teardrop")

        fun from(bot: Bot): BotDraft = BotDraft(bot.id, bot.name, bot.description, bot.avatarColor, bot.avatarShape,
            bot.backend, bot.command, if (bot.managedWorkspace) "" else bot.cwd, bot.model,
            bot.modelOptions, bot.fastMode, bot.pinned, bot.hidden, bot.notify, bot.notificationLevel, bot.connectors, bot.skills, bot.computer, bot.browser, bot.manageTeam ?: false, bot.fallbacks, bot.selfFallbacks,
            bot.offeredToNetwork, bot.reachableByAssistants, bot.mode, bot.compaction, bot.loginProfile, bot.maxThreads, bot.threadWorktrees,
            slowNearLimit = bot.slowNearLimit, slowNearLimitPercent = bot.slowNearLimitPercent,
            pauseNearLimit = bot.pauseNearLimit, pauseNearLimitPercent = bot.pauseNearLimitPercent,
            agentMessaging = bot.agentMessaging, harnessMcp = bot.harnessMcp, limits = bot.limits,
            // One the agent's own settings decide is never sent back as the bot's.
            idleCompaction = bot.idleCompaction.takeIf { bot.idleCompactionFrom == null },
            cacheWarming = bot.cacheWarming.takeIf { bot.cacheWarmingFrom == null },
            idleCompactionAfter = bot.idleCompactionAfter, idleCompactionSize = bot.idleCompactionSize,
            // A host with projects says where threads work: what tells its bots from an older host's.
            projects = bot.projects.takeIf { bot.worktreeMode != null }, worktreeMode = WorktreeMode.of(bot.worktreeMode),
            sharedFolders = bot.sharedFolders,
            threadAgent = bot.threadAgent, threadFallbacks = bot.threadFallbacks, threadMode = bot.threadMode,
            threadFastMode = bot.threadFastMode, threadCompaction = bot.threadCompaction)
    }
}

/**
 * A shared folder's name as typed, made what the host takes, a plain path inside the project (`node_modules`, `.cache/pip`):
 * trimmed, no `./` or trailing slash. Null for none, an absolute path or one that climbs out (`..`), which the host refuses.
 */
fun sharedFolderName(input: String): String? {
    val text = input.trim()
    val parts = text.split('/', '\\').filter { it.isNotEmpty() && it != "." }
    val absolute = text.startsWith('/') || text.startsWith('\\') || Regex("^[A-Za-z]:").containsMatchIn(text)
    return parts.takeUnless { it.isEmpty() || absolute || ".." in it }?.joinToString("/")
}

/** Where a bot's threads work (`worktreeMode`), with the line settings shows for each. */
@Serializable
enum class WorktreeMode(val title: String, val detail: String) {
    @SerialName("off") Off("Off", "Threads work in the project itself"),
    @SerialName("sideBySide") SideBySide("Side by side", "A thread gets its own worktree when another thread works in the same repository"),
    @SerialName("always") Always("Always", "Every thread works in a worktree of its own; your checkout is never touched");

    companion object {
        /** The mode named [wire] (its `@SerialName`); null for none or one this app doesn't know. */
        fun of(wire: String?): WorktreeMode? = entries.firstOrNull { serializer().descriptor.getElementName(it.ordinal) == wire }
    }
}
