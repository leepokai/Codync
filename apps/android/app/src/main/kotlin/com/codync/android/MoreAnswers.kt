package com.codync.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.codync.android.core.MarketConnector
import com.codync.android.core.MarketSkill
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay

/**
 * What the More tab's search asks its computer (iOS `MoreAnswers`): the skills to add, once, and the registry's connectors
 * for the words. What couldn't be answered is asked again on the next [search] or [loadSkills] for it: once the computer can
 * be reached again, and on Try again.
 */
internal class MoreAnswers(private val catalog: ConnectorCatalog<MarketConnector>, private val marketSkills: suspend () -> List<MarketSkill>) {
    /** The computer's skills; null until it answered. */
    private var listed by mutableStateOf<List<MarketSkill>?>(null)
    private var skillsError by mutableStateOf<String?>(null)
    /** The words the registry answered for: what it found for others is no result of these. */
    private var answered by mutableStateOf<String?>(null)

    val skills: List<MarketSkill> get() = listed.orEmpty()
    /** Why something couldn't be answered: the skills, or a page of the registry. */
    val error: String? get() = skillsError ?: catalog.error
    /** The registry's next page; null at the end, and when asking for that page failed. */
    val next: String? get() = if (catalog.error == null) catalog.cursor else null

    fun connectors(words: String): List<MarketConnector> = if (answered == words) catalog.items.items else emptyList()

    /** Whether something is still asked for [words]: until then, nothing found may only mean it isn't known yet. */
    fun waitsFor(words: String) = answered != words || (listed == null && skillsError == null)

    /** What to record when a search for [words] is closed with nothing opened from it. [found]: it has results. */
    fun closing(words: String, found: Boolean, online: Boolean): AnalyticsEvent.MoreSearched =
        if (!waitsFor(words) && error != null) AnalyticsEvent.MoreSearched(MoreSearch.Failed, if (online) MoreSearchError.Catalog else MoreSearchError.Unreachable)
        else AnalyticsEvent.MoreSearched(if (found) MoreSearch.Left else MoreSearch.Nothing)

    suspend fun loadSkills() {
        if (listed != null) return
        skillsError = null
        try { listed = marketSkills() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { skillsError = failure.message ?: "Couldn't load skills." }
    }

    /**
     * Asks for [words] once typing pauses; asked for them before, only for the page that failed. What was found for them
     * stays when the computer goes away.
     */
    suspend fun search(words: String) {
        if (answered == words) {
            if (catalog.error == null) return
            if (catalog.hasMore) return loadMore()
        }
        answered = null
        delay(300)
        catalog.load(words)
        answered = words
    }

    suspend fun loadMore() = catalog.loadMore()
}
