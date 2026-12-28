package com.codync.android

import com.codync.android.core.Bot
import com.codync.android.core.EncryptedChannel
import com.codync.android.core.HostClient

/** The computer's roster ([HostClient.bots]), reporting a read that was slow or went quiet (`roster_read_slow`). */
internal suspend fun readReportedRoster(channel: EncryptedChannel): List<Bot> {
    val started = System.nanoTime()
    val bots = try { HostClient.bots(channel) }
    catch (error: Exception) {
        AnalyticsEvent.RosterReadSlow.of(error, elapsedSince(started))?.let(Analytics::capture)
        throw error
    }
    AnalyticsEvent.RosterReadSlow.of(null, elapsedSince(started))?.let(Analytics::capture)
    return bots
}

private fun elapsedSince(started: Long): Long = (System.nanoTime() - started) / 1_000_000
