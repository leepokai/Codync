package com.codync.android.core

/** A count in a few characters: 812, 42.3k, 1.2M (a subagent's tokens, a thread's context). */
fun compactCount(n: Long): String {
    if (n < 1000) return "$n"
    val (div, unit) = if (n < 1_000_000) 1000.0 to "k" else 1_000_000.0 to "M"
    val tenths = Math.round(n / (div / 10))
    if (tenths >= 1000) return "${Math.round(n / div)}$unit"
    return (if (tenths % 10 == 0L) "${tenths / 10}" else "${tenths / 10}.${tenths % 10}") + unit
}
