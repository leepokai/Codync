package com.codync.android

import android.os.SystemClock

/** Polls [condition] until it holds or [timeoutMs] pass; whether it held. The one place instrumented tests sleep between polls. */
fun pollUntil(timeoutMs: Long, condition: () -> Boolean): Boolean {
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    while (!condition()) {
        if (SystemClock.elapsedRealtime() >= deadline) return false
        SystemClock.sleep(10) // sleep-ok: the poll interval of a loop that checks a condition under a deadline.
    }
    return true
}
