import Foundation
import Testing
@testable import CodyncSpeech

/// Plays a call to the detector in eighths of a second: `voice` and `quiet` levels, and words as the recognizer reports them.
private struct Call {
    var detector = PauseDetector()
    let pause: TimeInterval
    var quietLevel: Float = 0.1
    var voiceLevel: Float = 0.5
    /// Seconds heard so far, and when the detector first said it's over.
    private var clock = 0.0
    private(set) var overAt: TimeInterval?

    init(pause: TimeInterval) { self.pause = pause }

    mutating func hear(_ level: Float, _ seconds: TimeInterval) {
        for _ in 0..<Int(seconds * 8) {
            clock += 0.125
            detector.heard(level: level, for: 0.125)
            if overAt == nil, detector.isOver(after: pause) { overAt = clock }
        }
    }

    mutating func quiet(_ seconds: TimeInterval) { hear(quietLevel, seconds) }
    mutating func voice(_ seconds: TimeInterval) { hear(voiceLevel, seconds) }
    mutating func words(_ letters: Int) { detector.reported(letters) }
}

/// What's said is over a pause after the voice stopped, not after the recognizer's last report, which comes up to a
/// second later.
@Test(arguments: [1, 1.5, 2.5]) func itIsOverThePickedPauseAfterTheVoiceStops(pause: TimeInterval) {
    var call = Call(pause: pause)
    call.quiet(1)
    call.voice(2)
    call.words(20)
    call.quiet(0.75)
    call.words(24)
    call.quiet(3)
    #expect(call.overAt == 3 + pause)
}

/// SpeechTranscriber reports about once a second: with the voice going on, a second between two reports isn't a pause.
@Test func slowReportsDontCutASentence() {
    var call = Call(pause: 1)
    call.quiet(1)
    for letters in 1...8 {
        call.voice(1.5)
        call.words(letters * 6)
    }
    #expect(call.overAt == nil)
}

/// Sound without words (a cough, a door) is no sentence, and a word said before the first report still is.
@Test func aPauseCountsOnceThereAreWords() {
    var cough = Call(pause: 1)
    cough.quiet(1)
    cough.voice(0.25)
    cough.quiet(5)
    #expect(cough.overAt == nil)

    var yes = Call(pause: 1)
    yes.quiet(0.25)
    yes.voice(0.25)
    yes.quiet(1.5)
    yes.words(3)
    yes.quiet(0.125)
    #expect(yes.overAt == 2.125)
}

/// In constant noise, and with a voice too soft to stand out, no new words end it, a report later.
@Test func withoutAQuietTheWordsDecide() {
    var noise = Call(pause: 1)
    noise.voiceLevel = 0.42
    noise.quietLevel = 0.4
    noise.quiet(2)
    noise.voice(1)
    noise.words(10)
    noise.voice(1)
    noise.words(20)
    noise.quiet(1.75)
    #expect(noise.overAt == nil)
    // The mark after the words is no new word.
    noise.words(20)
    noise.quiet(1)
    #expect(noise.overAt == 6)
}

/// The next sentence starts without the last one's words, and the room's quiet stays known.
@Test func theNextSentenceWaitsForItsOwnWords() {
    var call = Call(pause: 1)
    call.quiet(1)
    call.voice(1)
    call.words(5)
    call.quiet(1.5)
    call.detector.startOver()
    #expect(!call.detector.isOver(after: 1))
    call.voice(0.5)
    call.words(3)
    #expect(!call.detector.isOver(after: 1))
    call.quiet(1)
    #expect(call.detector.isOver(after: 1))
}
