package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** The dictation bar's wave (iOS `VoiceWaveTests`). */
class VoiceTrackTest {
    @Test fun `a bar is the loudest moment of its time, the newest first`() {
        val track = VoiceTrack()
        assertEquals(0f, track.advance(0, 0f), 0f)
        track.advance(30, 0.8f)
        assertEquals(0.6f, track.advance(60, 0.2f), 0.001f)
        track.advance(110, 0.2f)
        track.advance(210, 0.2f)
        assertEquals(listOf(0f, 1f, 0f), (0 until 3).map(track::loudness))
    }

    @Test fun `after a while off screen it goes on from there`() {
        val track = VoiceTrack()
        track.advance(0, 0.8f)
        assertEquals(0f, track.advance(60_000, 0.8f), 0f)
        assertEquals(0f, track.loudness(0), 0f)
    }
}
