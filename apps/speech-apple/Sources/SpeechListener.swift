import Foundation
import os

let log = Logger(subsystem: "com.pokai.Codync", category: "Speech")

/// Turns sound into words as they're said. The client owns the microphone and hands over what it hears (`MicTap`), so a
/// recording does as well. Speech is heard in stretches: one ends at the pause a call sends after, or, without a pause
/// (dictation), only at `finish()`. What's too long for the recognizer is cut into more of them. No sound is lost between
/// two.
@MainActor
public final class SpeechListener {
    public enum Event: Equatable, Sendable {
        /// The microphone's first sound: from here on, what's said is heard.
        case started
        /// How loud it is, 0…1.
        case level(Float)
        /// The stretch so far; its last words may still change.
        case heard(String)
        /// The stretch is over, and this is all of it.
        case said(String)
        /// The recognizer never gave the last words of what's being said: it goes on, or is `said`, without them.
        case lastWordsMissing
        /// Nothing more will come.
        case failed(SpeechFailure)
    }

    /// One recognition: 16 kHz mono PCM16 in, until it ends; words out, until all of them are final. Throwing a
    /// `SpeechFailure` ends the listening; after any other error it's tried again.
    public typealias Recognize = @Sendable (AsyncStream<Data>) -> AsyncThrowingStream<SpeechResult, any Error>

    /// This long before a stretch is too long for the recognizer, it's cut at the first quiet moment: not within a word.
    private static let looksForQuiet: TimeInterval = 6

    private let recognize: Recognize
    private let longest: TimeInterval
    private let script: SpeechScript?
    private let pause: () -> TimeInterval?
    private let onEvent: (Event) -> Void

    private let sound: AsyncStream<(pcm: Data, level: Float)>.Continuation
    private var hearing: Task<Void, Never>?
    private var recognizing: Task<Void, Never>?
    /// Where the sound goes: the stretch being said now, whose words may still wait for the one before.
    private var stretch: Stretch
    private var detector = PauseDetector()
    private var failures = RecognitionFailures()
    /// The words of the stretches cut before the one being recognized.
    private var cut = ""
    /// Seconds of sound so far.
    private var clock: TimeInterval = 0
    /// Cancelled or failed: nothing more is said.
    private var isClosed = false

    /// `longest`: how much sound the recognizer hears in one go. `pause`: how long a quiet ends what's being said, asked as it
    /// goes; nil when only `finish()` does.
    public init(_ language: SpeechLanguage, recognize: @escaping Recognize, longest: TimeInterval = .infinity,
                pause: @escaping () -> TimeInterval? = { nil }, onEvent: @escaping (Event) -> Void) {
        self.recognize = recognize
        self.longest = longest
        self.pause = pause
        self.onEvent = onEvent
        script = language.script
        let (sounds, sound) = AsyncStream.makeStream(of: (pcm: Data, level: Float).self)
        let (stretches, next) = AsyncStream.makeStream(of: Stretch.self)
        self.sound = sound
        stretch = Stretch()
        next.yield(stretch)
        hearing = Task { [weak self] in
            for await (pcm, level) in sounds { self?.hear(pcm, level: level, next: next) }
            self?.stretch.end()
            next.finish()
        }
        recognizing = Task { [weak self] in
            for await stretch in stretches { await self?.settle(stretch) }
        }
    }

    /// The microphone's sound, from its own thread.
    public nonisolated func hear(_ pcm: Data, level: Float) {
        sound.yield((pcm, level))
    }

    /// No more sound comes: returns once the last words are out (`said`).
    public func finish() async {
        sound.finish()
        await recognizing?.value
    }

    /// Stops now; the words on their way are dropped.
    public func cancel() {
        isClosed = true
        sound.finish()
        hearing?.cancel()
        recognizing?.cancel()
    }

    // MARK: sound

    private func hear(_ pcm: Data, level: Float, next: AsyncStream<Stretch>.Continuation) {
        guard !isClosed else { return }
        if clock == 0 { onEvent(.started) }
        let seconds = Double(pcm.count) / Double(MicTap.bytesPerSecond)
        clock += seconds
        stretch.hear(pcm, for: seconds)
        onEvent(.level(level))
        detector.heard(level: level, for: seconds)
        let isSaid = pause().map(detector.isOver) ?? false
        guard isSaid || isFull else { return }
        stretch.end(cut: !isSaid)
        stretch = Stretch(sentence: isSaid ? stretch.sentence + 1 : stretch.sentence)
        next.yield(stretch)
        if isSaid { detector.startOver() }
    }

    /// Whether the stretch is too long for the recognizer, or soon will be and nothing is being said right now.
    private var isFull: Bool {
        stretch.length >= longest || (stretch.length >= longest - Self.looksForQuiet && detector.isQuiet)
    }

    // MARK: words

    /// Recognizes `stretch` until its last words are in, or don't come any more.
    private func settle(_ stretch: Stretch) async {
        await withTaskGroup(of: Void.self) { tasks in
            tasks.addTask { await self.follow(stretch) }
            tasks.addTask { await stretch.missesWords() }
            await tasks.next()
            tasks.cancelAll()
        }
    }

    /// Recognizes `stretch` to its end. A recognition that stops before it keeps its words, and another goes on after them.
    private func follow(_ stretch: Stretch) async {
        var said = cut
        while true {
            let startedAt = clock
            said = await words(of: stretch, after: said)
            guard !isClosed else { return }
            if stretch.isOver { break }
            if failures.stopped(after: clock - startedAt) { return fail(.recognition) }
            stretch.reopen()
        }
        if stretch.isGivenUp, said != cut {
            log.error("the recognizer never gave the last words")
            onEvent(.lastWordsMissing)
        }
        cut = stretch.isCut ? said : ""
        if !stretch.isCut, !said.isEmpty { onEvent(.said(said)) }
    }

    /// One recognition of `stretch`, its words after those `before` it.
    private func words(of stretch: Stretch, after before: String) async -> String {
        var transcript = Transcript()
        var words = before
        do {
            for try await result in recognize(stretch.sound) {
                guard !isClosed else { break }
                stretch.expectWords()
                transcript.heard(result)
                let said = transcript.text
                guard !said.isEmpty else { continue }
                failures.reset()
                words = before.continued(with: script?.written(said) ?? said)
                if stretch.sentence == self.stretch.sentence { detector.reported(words.spokenLength) }
                onEvent(.heard(words))
            }
        } catch let failure as SpeechFailure {
            fail(failure)
        } catch {
            // `follow` starts another one, or gives up: the reason makes no difference to it.
            log.error("recognition stopped: \(error.localizedDescription, privacy: .public)")
        }
        return words
    }

    private func fail(_ failure: SpeechFailure) {
        guard !isClosed else { return }
        onEvent(.failed(failure))
        cancel()
    }
}

/// Sound on its way to the recognizer in one go: what's said from one pause to the next, or a part of it.
@MainActor
private final class Stretch {
    /// Once all the sound is in, a recognizer that says nothing for this long won't give the last words.
    private static let patience: Duration = .seconds(3)

    /// Which sentence it's of, counted from the first: the parts of a long one have the same.
    let sentence: Int
    private(set) var sound: AsyncStream<Data>
    private var audio: AsyncStream<Data>.Continuation
    /// Seconds of sound its recognition has so far.
    private(set) var length: TimeInterval = 0
    /// All of its sound is in.
    private(set) var isOver = false
    /// It ended without a pause: the next one goes on with its words.
    private(set) var isCut = false
    private let over = AsyncStream.makeStream(of: Never.self)
    /// When its recognizer has kept the next words for too long.
    private var deadline = ContinuousClock.now
    /// Its last words were waited for in vain.
    var isGivenUp: Bool { deadline <= .now }

    init(sentence: Int = 0) {
        self.sentence = sentence
        (sound, audio) = AsyncStream.makeStream(of: Data.self)
    }

    func hear(_ pcm: Data, for seconds: TimeInterval) {
        audio.yield(pcm)
        length += seconds
    }

    func end(cut: Bool = false) {
        isOver = true
        isCut = cut
        audio.finish()
        expectWords()
        over.continuation.finish()
    }

    /// Its recognizer is at work (it starts, gave some words, or has all of the sound now): more words may come.
    func expectWords() { deadline = .now + Self.patience }

    /// Returns once all of its sound is in and the words after it have been missing for too long.
    func missesWords() async {
        expectWords()
        for await _ in over.stream {}
        while !isGivenUp, !Task.isCancelled { try? await Task.sleep(until: deadline) }
    }

    /// Fresh sound for another recognition: the one that stopped took the rest with it.
    func reopen() {
        (sound, audio) = AsyncStream.makeStream(of: Data.self)
        length = 0
    }
}
