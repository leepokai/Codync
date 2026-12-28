import Foundation
import Testing
@testable import CodyncUI

/// Each bar holds the loudest moment of its tenth of a second, the newest first, and there is none from before the recording.
@Test @MainActor func aBarIsTheLoudestMomentOfItsTime() {
    let track = VoiceTrack(), start = Date(timeIntervalSince1970: 0)
    func hear(_ level: Float, at seconds: TimeInterval) -> CGFloat { track.advance(to: start + seconds, level: level) }
    #expect(hear(0, at: 0) == 0)
    _ = hear(0.8, at: 0.03)
    #expect(abs(hear(0.2, at: 0.06) - 0.6) < 0.001)
    _ = hear(0.2, at: 0.11)
    _ = hear(0.2, at: 0.21)
    #expect((0..<3).map(track.loudness) == [0, 1, 0])
}

/// After a while off screen it goes on from there, with no burst of bars for the time away.
@Test @MainActor func theWaveGoesOnAfterAWhileAway() {
    let track = VoiceTrack(), start = Date(timeIntervalSince1970: 0)
    _ = track.advance(to: start, level: 0.8)
    #expect(track.advance(to: start + 60, level: 0.8) == 0)
    #expect(track.loudness(0) == 0)
}
