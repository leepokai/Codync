package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * The pull request a thread is tied to (`work[].pr`), as its host looked it up with the user's `gh`: the newest
 * for its worktree's branch, else one its thread reported. The same words and symbols as the iPhone's
 * `PullRequest` and the desktop's `shared/pull-request.ts`.
 */
@Serializable
data class PullRequest(
    val number: Long,
    val url: String,
    val state: PullState,
    /** Null when it has none, or the host didn't say. */
    val checks: PullChecks? = null,
    /** Null when none is asked for. */
    val review: PullReview? = null,
) {
    /** What it says to a screen reader: "Pull request #12, Merged, Checks passing, Approved", each part looked up with [tr]. */
    fun label(tr: (String) -> String): String {
        val status = listOfNotNull(state.word, checks?.word, review?.word).joinToString(", ") { tr(it) }
        return fill(tr("Pull request #{number}, {status}"), "number" to number.toString(), "status" to status)
    }
}

@Serializable
enum class PullState(val wire: String, val symbol: String, val word: String) {
    @SerialName("open") Open("open", "arrow.triangle.pull", "In review"),
    @SerialName("draft") Draft("draft", "arrow.triangle.pull", "Draft"),
    @SerialName("merged") Merged("merged", "arrow.triangle.merge", "Merged"),
    @SerialName("closed") Closed("closed", "xmark.circle", "Closed"),
}

@Serializable
enum class PullChecks(val wire: String, val symbol: String, val word: String) {
    @SerialName("passing") Passing("passing", "checkmark", "Checks passing"),
    @SerialName("failing") Failing("failing", "xmark", "Checks failing"),
    @SerialName("pending") Pending("pending", "clock", "Checks running"),
}

@Serializable
enum class PullReview(val wire: String, val word: String) {
    @SerialName("approved") Approved("approved", "Approved"),
    @SerialName("changesRequested") ChangesRequested("changesRequested", "Changes requested"),
    @SerialName("reviewRequired") ReviewRequired("reviewRequired", "Review required"),
}

/** `refreshThreadPr`'s answer: a shown thread's pull request after the computer looked it up again (null: it has
 *  none). The bot's `work` carries it too; an older thread, past `work`, shows this one. */
data class ShownPull(val pr: PullRequest?)

/** `refreshThreadPr`'s answer, read leniently: a pull request it can't read is none. */
fun shownPull(answer: JsonElement): ShownPull = ShownPull(pullRequest((answer as? JsonObject)?.get("pr")))

/** A task's `pr`, read leniently: none without a number, an https link or a state this app knows; checks or a review
 *  it doesn't know read as none. */
internal fun pullRequest(item: JsonElement?): PullRequest? {
    val fields = item as? JsonObject ?: return null
    fun text(key: String) = (fields[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    val number = (fields["number"] as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull ?: return null
    val url = text("url")?.takeIf { it.startsWith("https://") } ?: return null
    val state = PullState.entries.firstOrNull { it.wire == text("state") } ?: return null
    return PullRequest(
        number, url, state,
        checks = PullChecks.entries.firstOrNull { it.wire == text("checks") },
        review = PullReview.entries.firstOrNull { it.wire == text("review") },
    )
}
