package com.codync.android

import com.codync.android.core.VoicePhase
import com.codync.android.core.VoiceProvider
import com.codync.android.core.VoiceState
import org.junit.Assert.assertEquals
import org.junit.Test

class CallNotificationTest {
    @Test fun theNotificationShowsTheCallThenTheBotsProgress() {
        val listening = VoiceState(phase = VoicePhase.Listening, provider = VoiceProvider.Gemini)
        assertEquals("Listening · Gemini", text(listening, null))
        assertEquals("Listening · Gemini · Running the tests", text(listening, "Running the tests"))
        assertEquals("Speaking\nRunning the tests",
            callNotificationText(VoiceState(phase = VoicePhase.Speaking), "Running the tests", { it }, "\n"))
        assertEquals("Muted", text(listening.copy(muted = true), " "))
        assertEquals("Reconnecting…", text(VoiceState(phase = VoicePhase.Reconnecting), null))
    }

    @Test fun theNotificationSpeaksTheAppsLanguage() {
        val spoken = mapOf("Listening" to "正在聆聽", "On device" to "裝置端", "Running the tests" to "正在跑測試")
        assertEquals("正在聆聽 · 裝置端 · 正在跑測試",
            callNotificationText(VoiceState(phase = VoicePhase.Listening), "Running the tests", { spoken[it] ?: it }))
    }

    private fun text(state: VoiceState, progress: String?) = callNotificationText(state, progress, { it })

    @Test fun theChronometerCountsFromTheCallsStart() {
        assertEquals(1_000_000L - 43_000L, callStartedWallClock(startedAt = 7_000, nowElapsed = 50_000, nowWall = 1_000_000))
        assertEquals(1_000_000L, callStartedWallClock(startedAt = null, nowElapsed = 50_000, nowWall = 1_000_000))
    }
}
