import AVFoundation
import CodyncSpeech
@preconcurrency import Speech
import os

/// SFSpeechRecognizer: hears every language on a Mac that can't use the newer recognizers, before macOS 26 or with Intel.
/// It hears on the Mac itself where it can, else at Apple's servers; it asks the user for Speech Recognition, needs Siri or
/// Dictation on, and has no model to download.
enum OlderRecognizer {
    static let languages = SpeechCatalog.Recognizer(.speechRecognizer, locales: { Array(SFSpeechRecognizer.supportedLocales()) },
                                                    match: { SFSpeechRecognizer(locale: $0)?.locale })

    /// Whether the user lets the app use Speech Recognition, asked the first time.
    static func allowed() async -> Bool {
        await withCheckedContinuation { done in
            SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0 == .authorized) }
        }
    }

    /// Where it hears a language, which decides what it needs to miss no words.
    enum Place {
        case mac, servers

        init(_ recognizer: SFSpeechRecognizer?) { self = recognizer?.supportsOnDeviceRecognition == true ? .mac : .servers }

        /// How much sound it hears in one go. The servers hear a minute, and nothing after it: a stretch for them, with the quiet
        /// around it (`feed`), stays below that.
        var longest: TimeInterval { self == .servers ? 56 : .infinity }

        /// The seconds of quiet it hears first. The servers miss the fewest first words with 2.5; an Intel Mac would take a
        /// second more to hear that itself.
        var quiet: TimeInterval { self == .servers ? 2.5 : 0.5 }
    }

    static func longest(in locale: Locale) -> TimeInterval { Place(SFSpeechRecognizer(locale: locale)).longest }

    static func recognize(in locale: Locale) -> SpeechListener.Recognize {
        { sound in recognize(sound, in: locale) }
    }

    /// Gives the recognizer `sound` with quiet before it and half a second after. It misses words where a voice starts right
    /// with the sound, as when someone speaks at once or goes on after a cut, and the end of the last one where it stops with it.
    static func feed(_ sound: AsyncStream<Data>, at place: Place, to append: (AVAudioPCMBuffer) -> Void) async {
        func hear(_ pcm: Data) { MicTap.buffer(pcm).map(append) }
        func beQuiet(for seconds: TimeInterval) { hear(Data(count: Int(seconds * Double(MicTap.bytesPerSecond)))) }
        beQuiet(for: place.quiet)
        for await pcm in sound { hear(pcm) }
        beQuiet(for: 0.5)
    }

    private static func recognize(_ sound: AsyncStream<Data>, in locale: Locale) -> AsyncThrowingStream<SpeechResult, any Error> {
        AsyncThrowingStream { results in
            guard let recognizer = SFSpeechRecognizer(locale: locale), recognizer.isAvailable else {
                return results.finish(throwing: SpeechFailure.language)
            }
            let place = Place(recognizer)
            let request = SFSpeechAudioBufferRecognitionRequest()
            request.shouldReportPartialResults = true
            request.addsPunctuation = true
            request.requiresOnDeviceRecognition = place == .mac
            let segments = OSAllocatedUnfairLock(initialState: SpeechSegments(from: place))
            let task = recognizer.recognitionTask(with: request) { result, error in
                if let result {
                    let ends = result.isFinal || result.speechRecognitionMetadata != nil
                    let words = result.bestTranscription.formattedString
                    let text = segments.withLock { $0.heard(words, ends: ends) }
                    results.yield(SpeechResult(text: text, isFinal: result.isFinal))
                }
                if let error { results.finish(throwing: isDictationOff(error) ? SpeechFailure.dictationOff : error) }
                if result?.isFinal == true { results.finish() }
            }
            let feeding = Task {
                await feed(sound, at: place, to: request.append)
                request.endAudio()
            }
            results.onTermination = { _ in
                feeding.cancel()
                task.cancel()
            }
        }
    }

    /// "Siri and Dictation are disabled": recognition on the Mac needs one of them on.
    private static func isDictationOff(_ error: any Error) -> Bool {
        let error = error as NSError
        return error.domain == "kLSRErrorDomain" && error.code == 201
    }
}

/// SFSpeechRecognizer's results as one transcript. After a pause of a second or two, on the Mac itself (macOS 15), it starts
/// its transcript over with only the new words and no final result; the words before stay, and the new ones go after them.
struct SpeechSegments {
    /// A result this long after the one before follows a pause; revisions come while the words are still being said.
    private static let pause: TimeInterval = 1
    /// Whether the transcript starts over. From Apple's servers each result is all of it: after a short loss of the network they
    /// send it again from its first word, and other words in the middle are a revision, whenever they come.
    private let startingOver: Bool
    /// The segments before the current one.
    private var done = ""
    private var current = ""
    /// The recognizer closed `current` (a final result, or metadata marking the end of what was said).
    private var ended = false
    /// When `current` came.
    private var last = Date.distantPast

    init(from place: OlderRecognizer.Place) { startingOver = place == .mac }

    /// Everything heard so far, given the recognizer's latest result.
    mutating func heard(_ text: String, ends: Bool, at time: Date = .now) -> String {
        guard startingOver else { return text }
        if !current.isEmpty, startsOver(text, ends: ends, gap: time.timeIntervalSince(last)) { done = done.joined(with: current) }
        current = text
        ended = ends
        last = time
        return done.joined(with: text)
    }

    private func startsOver(_ text: String, ends: Bool, gap: TimeInterval) -> Bool {
        // After a closed segment, only all of its words going on are the same segment; other words are the next one.
        if ended { return !continues(text, share: 1) }
        if continues(text, share: 0.5) { return false }
        // An empty result keeps the words before it.
        if text.isEmpty { return true }
        // A result that closes the segment is its last revision.
        if ends { return false }
        // ponytail: no end marker, so other words after a pause are a new segment; a revision of more than half
        // the segment's start that comes after a pause stays beside the words it revises.
        return gap >= Self.pause
    }

    /// `text` starts with at least `share` of `current`, ignoring case, spaces and punctuation: the same words, revised
    /// or going on.
    private func continues(_ text: String, share: Double) -> Bool {
        let letters = { (text: String) in text.lowercased().filter { $0.isLetter || $0.isNumber } }
        let before = letters(current)
        let same = zip(before, letters(text)).prefix { $0.0 == $0.1 }.count
        return Double(same) >= Double(before.count) * share
    }
}
