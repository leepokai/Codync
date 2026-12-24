import Foundation

/// When someone on a call has finished a sentence: their voice stayed quiet for the pause they picked, after words came.
/// Recognizers can't tell: SpeechTranscriber reports about once a second, so its silence alone would cut sentences short.
/// All times are seconds of sound, so a recording gives the same answer at any speed.
struct PauseDetector {
    /// Speech is at least this much louder than the quiet around it (6 dB on `MicTap`'s scale).
    private static let voiceAboveQuiet: Float = 0.12
    /// …and this far from the quiet to the loudest voice.
    private static let voiceShare: Float = 0.4
    /// How fast the quiet and the loudest voice are forgotten, per second: the room or the distance changes.
    private static let drift: Float = 0.02
    /// A word is written at most this long after it's said: SpeechTranscriber's first report comes 2 s into a stretch…
    private static let reportDelay: TimeInterval = 2.1
    /// …and the next ones less than a second apart.
    private static let reportInterval: TimeInterval = 1
    /// Longer than a voice is quiet within a word.
    private static let betweenWords: TimeInterval = 0.2

    private var clock: TimeInterval = 0
    private var quiet: Float = 1
    private var loudest: Float = 0
    private var lastVoice = -TimeInterval.infinity
    /// The stretch's words so far, when the last of them came, and whether the voice saying them stood out.
    private var words = 0
    private var lastWords: TimeInterval?
    private var hearsVoice = false

    /// `seconds` of sound at `level` (0…1).
    mutating func heard(level: Float, for seconds: TimeInterval) {
        clock += seconds
        let drift = Self.drift * Float(seconds)
        quiet = min(level, quiet + drift)
        loudest = max(level, loudest - drift)
        if level >= quiet + max(Self.voiceAboveQuiet, Self.voiceShare * (loudest - quiet)) { lastVoice = clock }
    }

    /// The recognizer has `count` letters of the stretch so far. The same or fewer are a revision, not new words.
    mutating func reported(_ count: Int) {
        defer { words = count }
        guard count > words else { return }
        lastWords = clock
        hearsVoice = clock - lastVoice <= Self.reportDelay
    }

    /// Whether the stretch is over after a quiet `pause`. Where the voice doesn't stand out (constant noise, a soft voice),
    /// no new words for as long say it, plus the time the recognizer may take to report one.
    func isOver(after pause: TimeInterval) -> Bool {
        guard let lastWords else { return false }
        return (hearsVoice && clock - lastVoice >= pause) || clock - lastWords >= pause + Self.reportInterval
    }

    /// Whether nobody is speaking right now, as between two words.
    var isQuiet: Bool { clock - lastVoice >= Self.betweenWords }

    /// The next stretch: the room stays as it was.
    mutating func startOver() {
        words = 0
        lastWords = nil
        hearsVoice = false
    }
}
