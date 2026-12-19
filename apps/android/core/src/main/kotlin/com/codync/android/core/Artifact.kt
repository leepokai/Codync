package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement

/**
 * A self-contained HTML document a bot published for the user (`host/src/chat/artifacts.rs`). Its HTML comes from
 * `readArtifact`; publishing again under the same id replaces it and moves `updatedAt`.
 */
@Serializable data class Artifact(
    val id: String,
    val botId: String,
    val title: String,
    val size: Long,
    val sha256: String = "",
    val createdAt: Long = 0,
    val updatedAt: Long = 0,
    /** Its newest card in the bot's chat, what a message about the artifact replies to; null when no card was posted
     *  (a group chat or another bot's request). */
    val entryId: String? = null,
    val rev: Long = 0,
) {
    companion object {
        const val MAX_BYTES = 5L * 1024 * 1024

        fun decode(value: JsonElement): Artifact = WireJson.decodeFromJsonElement<Artifact>(value).also {
            require(it.id.isNotBlank() && it.botId.isNotBlank() && it.size in 0..MAX_BYTES) { "The computer sent an invalid artifact." }
        }
    }
}

/** How a message about artifact `artifactId` quotes its card (`entryId`) until the computer's own quote arrives. */
fun artifactQuote(entryId: String, botId: String, artifactId: String, title: String) = ReplyQuote(entryId, botId, "Artifact: $title", artifactId)

/** The draft of the message box under an artifact, apart from its chat's (deleting the bot drops both). */
fun artifactDraftKey(botId: String, artifactId: String) = "$botId/artifact/$artifactId"

/** What an artifact card in the chat carries (`data.artifact`): the artifact and the version it announced. */
@Serializable data class ArtifactCard(val id: String, val title: String = "", val updatedAt: Long = 0)

/** An artifact's HTML as last read. */
data class ArtifactHtml(val updatedAt: Long, val text: String, val sha256: String)

/**
 * One computer's artifacts: their details by id (from `library`, `readArtifact` and the `artifact` events) and the HTML of the
 * ones shown, read again once a newer version is known.
 */
data class ArtifactCache(
    val details: Map<String, Artifact> = emptyMap(),
    val html: Map<String, ArtifactHtml> = emptyMap(),
    /** Why an artifact's HTML couldn't be read, until it's read again. */
    val failures: Map<String, String> = emptyMap(),
    private val connections: Map<String, Long> = emptyMap(),
    private val discardedCardTimes: Map<String, Long> = emptyMap(),
) {
    fun titleRevisionRegressed(artifact: Artifact, connection: Long): Boolean = details[artifact.id]?.let { known ->
        connections[artifact.id] != connection && artifact.rev > 0 && known.rev > artifact.rev && known.title != artifact.title
    } == true

    fun upsert(artifact: Artifact, connection: Long = 0): ArtifactCache {
        val id = artifact.id
        val known = details[id]
        val earlierConnection = connections[id] != connection
        if (known != null && !earlierConnection && known.isNewerThan(artifact)) return this
        val discardedTime = known?.updatedAt?.takeIf { earlierConnection && it > artifact.updatedAt }
        val discardedHtml = earlierConnection && html[id]?.let { it.updatedAt > artifact.updatedAt || it.sha256 != artifact.sha256 } == true
        return copy(
            details = details + (id to artifact),
            connections = connections + (id to connection),
            // An old card in the chat can still name the discarded publish time.
            discardedCardTimes = if (discardedTime != null) discardedCardTimes + (id to maxOf(discardedCardTimes[id] ?: 0, discardedTime)) else discardedCardTimes,
            html = if (discardedHtml) html - id else html,
            failures = if (earlierConnection) failures - id else failures,
        )
    }

    fun store(artifact: Artifact, text: String, connection: Long = 0): ArtifactCache {
        val next = upsert(artifact, connection)
        val id = artifact.id
        val known = next.details.getValue(id)
        if (artifact.updatedAt != known.updatedAt || artifact.sha256 != known.sha256) return next
        return next.copy(html = next.html + (id to ArtifactHtml(artifact.updatedAt, text, artifact.sha256)), failures = next.failures - id)
    }

    fun fail(id: String, message: String): ArtifactCache = copy(failures = failures + (id to message))

    /** The newest version of an artifact known here; `announced` is the version a card names. */
    fun newest(id: String, announced: Long = 0): Long = maxOf(cardTime(id, announced), details[id]?.updatedAt ?: 0)

    /** The HTML held is older than the newest version known, or missing. */
    fun needsRead(id: String, announced: Long = 0, connection: Long = 0): Boolean =
        connections[id] != connection || matchingHtml(id, announced) == null

    fun matchingHtml(id: String, announced: Long = 0): ArtifactHtml? =
        html[id]?.takeIf { it.updatedAt >= newest(id, announced) && it.sha256 == details[id]?.sha256 }

    /** A card's title: the artifact's own once it is as new as the card. */
    fun title(card: ArtifactCard): String = details[card.id]?.takeIf { it.updatedAt >= cardTime(card.id, card.updatedAt) }?.title ?: card.title

    private fun cardTime(id: String, announced: Long): Long = announced.takeIf { it > (discardedCardTimes[id] ?: 0) } ?: 0

    /** A chat's Library: its bot's artifacts as known here (events keep them current) with the files `listed` names, newest first. */
    fun library(botId: String, listed: List<LibraryItem>): List<LibraryItem> =
        (details.values.filter { it.botId == botId }.map { LibraryItem.ArtifactItem(it.updatedAt, it) } + listed.filter { it !is LibraryItem.ArtifactItem })
            .sortedByDescending { it.at }
}

private fun Artifact.isNewerThan(other: Artifact): Boolean = when {
    rev > 0 && other.rev > 0 -> rev > other.rev
    updatedAt != other.updatedAt -> updatedAt > other.updatedAt
    else -> rev > 0 && other.rev <= 0
}
