package com.codync.android.core

/** Every row of the list, whatever it stands under. */
val <T> ThreadSections<T>.rows: List<ThreadRow<T>> get() = needsYou + groups.flatMap { it.rows } + byStatus.flatMap { it.second } + recent

/**
 * These rows where [held] has them, each as it is now, and after them the older ones that a further page brought (iOS
 * `ThreadSections.inPlaces`). A newer one isn't there yet; what is gone is gone.
 */
fun <T> ThreadSections<T>.inPlaces(held: ThreadSections<T>): ThreadSections<T> {
    val newest = held.rows.maxOfOrNull { it.task.createdAt } ?: return this
    val places = held.rows.mapTo(HashSet()) { it.id }
    val now = rows.associateBy { it.id }
    fun placed(was: List<ThreadRow<T>>, current: List<ThreadRow<T>>) =
        was.mapNotNull { now[it.id] } + current.filter { it.id !in places && it.task.createdAt <= newest }
    val shown = held.groups.mapTo(HashSet()) { it.key }
    val standing = held.groups.map { group -> group.copy(rows = placed(group.rows, groups.firstOrNull { it.key == group.key }?.rows.orEmpty())) }
    val further = groups.filter { it.key !in shown }.map { it.copy(rows = placed(emptyList(), it.rows)) }
    return ThreadSections(
        needsYou = placed(held.needsYou, needsYou),
        groups = (standing + further).filter { it.rows.isNotEmpty() },
        recent = placed(held.recent, recent),
        byStatus = StatusGroup.entries.map { it to placed(held.under(it), under(it)) }.filter { (_, rows) -> rows.isNotEmpty() },
    )
}

private fun <T> ThreadSections<T>.under(status: StatusGroup): List<ThreadRow<T>> = byStatus.firstOrNull { it.first == status }?.second.orEmpty()
