package com.codync.android

/**
 * The rows of a list that a finger is about to pick from, kept in their places (iOS `HeldRows`): while the list is open, what
 * only moves a row (a new message, another status) shows at its next opening, or the finger lands on the row that slid
 * under it. [key] tells the rows apart.
 */
internal class HeldRows<Row : Any>(private val key: (Row) -> Any) {
    private var rows: List<Row> = emptyList()
    private var arrangement: Any? = null

    /**
     * [now] in the places its rows were held in, each as it is now. [arrangement]: which rows there are and how the user has them
     * laid out; when that changes they are held as they stand now, and so are the first ones after [release].
     */
    fun inPlace(now: List<Row>, arrangement: Any): List<Row> {
        if (arrangement != this.arrangement) {
            rows = now
            this.arrangement = arrangement
            return now
        }
        val byKey = now.associateBy(key)
        return rows.map { byKey[key(it)] ?: it }
    }

    /** From here on they stand where they are at the moment. */
    fun release() {
        rows = emptyList()
        arrangement = null
    }
}
