package com.codync.android

/**
 * The fallback rows' ids beside the form's steps, one per step in the same order (iOS `FallbackRowOrder`). Another
 * device's save or the form's reset can change the steps before the rows catch up, so an edit made on rows that no
 * longer match the steps does nothing.
 */
internal data class FallbackRowOrder<T>(val ids: List<String>, val steps: List<T>) {
    /** Row [id] and its step gone; null when the rows don't match the steps or have no such row. */
    fun removing(id: String): FallbackRowOrder<T>? {
        val at = ids.indexOf(id)
        if (ids.size != steps.size || at < 0) return null
        return FallbackRowOrder(ids.filterIndexed { i, _ -> i != at }, steps.filterIndexed { i, _ -> i != at })
    }

    /** The rows in [order] with their steps; null when the rows don't match the steps or [order] isn't these rows moved. */
    fun reordered(order: List<String>): FallbackRowOrder<T>? {
        val from = order.map(ids::indexOf)
        if (ids.size != steps.size || from.size != ids.size || from.any { it < 0 } || from.toSet().size != from.size) return null
        return FallbackRowOrder(order, from.map(steps::get))
    }
}
