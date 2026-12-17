package com.codync.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import com.codync.android.core.AgentModels
import com.codync.android.core.runLabel
import com.codync.android.design.tr
import com.codync.android.core.LinkState
import kotlinx.coroutines.CancellationException

/** Reads an agent login's models: (backend, login profile, read the agent again, the saved bot asking). */
internal typealias ModelLoad = suspend (String, String?, Boolean, String?) -> AgentModels

/**
 * One agent login's model list as its computer's host has it, for the model pickers (iOS `AgentModelCatalog`): the list
 * the computer gave last ([kept], from `AppState.modelLists`, which the host's `models` events keep current) shows at
 * once, and is asked for again when the link comes back. [retry] (the refresh) asks the computer to read it from the
 * agent again. A [botId] asks for one saved bot's permission modes (Antigravity's Turbo), which the computer only
 * offers where that bot is eligible. A reply with host-provided Turbo stays in this catalog and does not replace
 * [AppState.modelLists]; an older host's shared reply can still be kept there.
 */
internal class ModelCatalog(private val kept: State<AgentModels?>) {
    private data class Scope(val computerId: String?, val backend: String, val loginProfile: String?, val botId: String?)

    /** The last unscoped answer here, for a loader that doesn't keep its lists in the store. */
    private var answer by mutableStateOf<AgentModels?>(null)
    /** The last bot-scoped answer, only for the permission control that asked for it. */
    private var scoped by mutableStateOf<AgentModels?>(null)
    private var scope by mutableStateOf<Scope?>(null)
    private var answerScope by mutableStateOf<Scope?>(null)
    private var scopedScope by mutableStateOf<Scope?>(null)
    private var requestGeneration = 0

    private val matchedScoped: AgentModels?
        get() = scoped?.takeIf { scope != null && scopedScope == scope }
    private val matchedAnswer: AgentModels?
        get() = answer?.takeIf {
            val current = scope
            val recorded = answerScope
            current != null && recorded != null &&
                recorded.computerId == current.computerId &&
                recorded.backend == current.backend &&
                recorded.loginProfile == current.loginProfile
        }

    val catalog: AgentModels? get() = kept.value ?: matchedAnswer ?: matchedScoped
    /** Where the permission control reads its modes: the agent's list with a matching bot-scoped answer's Turbo added. */
    val modeCatalog: AgentModels? get() = catalog?.withTurbo(matchedScoped) ?: matchedScoped
    var loading by mutableStateOf(false)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    /** Bumped to read the list from the agent again. */
    var retry by mutableIntStateOf(0)
    /** The refreshes [load] has seen. */
    private var asked = 0

    /** What [load] read last, for [refresh]. */
    private var last: (suspend (Boolean) -> Unit)? = null

    /** [asks]: the refreshes asked for so far; one more than last time reads the agent again. */
    suspend fun load(load: ModelLoad, backend: String, loginProfile: String?, botId: String? = null, online: Boolean = true, asks: Int = 0, computerId: String? = null) {
        val refresh = asks != asked
        asked = asks
        last = { read(load, backend, loginProfile, botId, online, it, computerId) }
        read(load, backend, loginProfile, botId, online, refresh, computerId)
    }

    /** Has the computer read the list from the agent again, returning once it has (pull to refresh). */
    suspend fun refresh() { last?.invoke(true) }

    private suspend fun read(load: ModelLoad, backend: String, loginProfile: String?, botId: String?, online: Boolean, refresh: Boolean, computerId: String?) {
        val nextScope = Scope(computerId, backend, loginProfile, botId)
        requestGeneration += 1
        val generation = requestGeneration
        if (scope != nextScope) {
            scope = nextScope
            scoped = null
            scopedScope = null
        }
        failure = null; loading = false
        // A custom command lists no models, only its permission choices: a host too old to answer says nothing.
        val custom = backend == "custom"
        if (!online) {
            if (catalog == null && !custom) failure = "Connect to this computer to load its models. You can still enter a model ID."
            return
        }
        loading = true
        try {
            val models = load(backend, loginProfile, refresh, botId)
            if (generation == requestGeneration && scope == nextScope) {
                if (botId == null) {
                    scoped = null; scopedScope = null; answerScope = nextScope; answer = models
                } else {
                    scopedScope = nextScope; scoped = models
                }
            }
        }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) { if (generation == requestGeneration && scope == nextScope && !custom) failure = "Couldn't load models: ${error.message ?: "Try again."}" }
        finally { if (generation == requestGeneration) loading = false }
    }
}

/**
 * [backend]'s models for [loginProfile] on [state]'s computer, loaded again when the link comes back or on `retry`.
 * A [botId] asks for that one bot's permission modes; its answer is kept in this catalog, not the app's shared lists.
 */
@Composable internal fun rememberModelCatalog(state: AppState, load: ModelLoad, backend: String, loginProfile: String?, botId: String? = null): ModelCatalog {
    val online = state.actualConnection is LinkState.Ready
    val kept = rememberUpdatedState(state.modelLists[modelListKey(backend, loginProfile)])
    // The list belongs to the computer, the agent and its login profile; a bot's own permission modes are not shared.
    val models = remember(state.computer.id, backend, loginProfile, botId) { ModelCatalog(kept) }
    LaunchedEffect(state.computer.id, backend, loginProfile, botId, online, models.retry) { models.load(load, backend, loginProfile, botId, online, models.retry, state.computer.id) }
    return models
}

/** What a compact run chip names for [model] and [options], with its catalog loading while the chip shows. */
@Composable internal fun rememberRunModelLabel(state: AppState, load: ModelLoad, backend: String, loginProfile: String?, model: String?,
    options: Map<String, String>): String =
    rememberModelCatalog(state, load, backend, loginProfile).catalog.runLabel(model, options, tr("Default"), tr("Default · {name}"))
