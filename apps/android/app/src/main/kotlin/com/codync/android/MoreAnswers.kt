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
 * for the words. What the computer couldn't answer while it was away is asked again once it can be reached.
 */
internal class MoreAnswers(val connectors: ConnectorCatalog<MarketConnector>, private val marketSkills: suspend () -> List<MarketSkill>) {
    /** The computer's skills; null until it answered. */
    private var listed by mutableStateOf<List<MarketSkill>?>(null)
    private var skillsError by mutableStateOf<String?>(null)
    /** The words the registry answered for: before that, nothing found may only mean it wasn't asked yet. */
    private var answered by mutableStateOf<String?>(null)

    val skills: List<MarketSkill> get() = listed.orEmpty()
    val error: String? get() = skillsError ?: connectors.error

    fun waitsFor(words: String) = answered != words

    suspend fun loadSkills() {
        if (listed != null) return
        skillsError = null
        try { listed = marketSkills() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { skillsError = failure.message ?: "Couldn't load skills." }
    }

    /** Asks for [words] once typing pauses. What was found for them stays when the computer goes away. */
    suspend fun search(words: String, online: Boolean) {
        if (answered == words && !(online && connectors.error != null)) return
        answered = null
        delay(300)
        connectors.load(words)
        answered = words
    }
}
