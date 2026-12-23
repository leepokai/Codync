import Foundation
import os

let log = Logger(subsystem: "com.pokai.Codync", category: "Speech")

/// Turns sound into words as they're said. The client owns the microphone and hands over what it hears (`MicTap`), so a
/// recording does as well. Speech is heard in stretches: one ends at the pause a call sends after, or, without a pause
/// (dictation), only at `finish()`. No sound is lost between two of them.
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
        /// Nothing more will come.
        case failed(SpeechFailure)
    }

    /// One recognition: 16 kHz mono PCM16 in, until it ends; words out, until all of them are final. Throwing a
    /// `SpeechFailure` ends the listening; after any other error it's tried again.
    public typealias Recognize = @Sendable (AsyncStream<Data>) -> AsyncThrowingStream<SpeechResult, any Error>

    /// A recognizer that keeps the last words this long won't give them.
    private static let lastWords: Duration = .seconds(3)

    private let recognize: Recognize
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
    /// Seconds of sound so far.
    private var clock: TimeInterval = 0
    /// Cancelled or failed: nothing more is said.
    private var isClosed = false

    /// `pause`: how long a quiet ends what's being said, asked as it goes; nil when only `finish()` does.
    public init(_ language: SpeechLanguage, recognize: @escaping Recognize, pause: @escaping () -> TimeInterval? = { nil },
                onEvent: @escaping (Event) -> Void) {
        self.recognize = recognize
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
            for await stretch in stretches { await self?.follow(stretch) }
        }
    }

    /// The microphone's sound, from its own thread.
    public nonisolated func hear(_ pcm: Data, level: Float) {
        sound.yield((pcm, level))
    }

    /// No more sound comes: returns once the last words are out (`said`).
    public func finish() async {
        sound.finish()
        let limit = Task { [recognizing] in
            try await Task.sleep(for: Self.lastWords)
            recognizing?.cancel()
        }
        await recognizing?.value
        limit.cancel()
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
        stretch.audio.yield(pcm)
        onEvent(.level(level))
        detector.heard(level: level, for: seconds)
        guard let pause = pause(), detector.isOver(after: pause) else { return }
        stretch.end()
        stretch = Stretch()
        next.yield(stretch)
        detector.startOver()
    }

    // MARK: words

    /// Recognizes `stretch` to its end. A recognition that stops before it keeps its words, and another goes on after them.
    private func follow(_ stretch: Stretch) async {
        var said = ""
        while true {
            let startedAt = clock
            said = await words(of: stretch, after: said)
            guard !isClosed else { return }
            if stretch.isOver { break }
            if failures.stopped(after: clock - startedAt) { return fail(.recognition) }
            stretch.reopen()
        }
        if !said.isEmpty { onEvent(.said(said)) }
    }

    /// One recognition of `stretch`, its words after those `before` it.
    private func words(of stretch: Stretch, after before: String) async -> String {
        var transcript = Transcript()
        var words = before
        do {
            for try await result in recognize(stretch.sound) {
                guard !isClosed else { break }
                transcript.heard(result)
                let said = transcript.text
                guard !said.isEmpty else { continue }
                failures.reset()
                words = before.joined(with: script?.written(said) ?? said)
                if stretch === self.stretch { detector.reported(words.spokenLength) }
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

/// Sound on its way to the recognizer, from one pause to the next.
@MainActor
private final class Stretch {
    private(set) var sound: AsyncStream<Data>
    private(set) var audio: AsyncStream<Data>.Continuation
    /// All of its sound is in.
    private(set) var isOver = false

    init() { (sound, audio) = AsyncStream.makeStream(of: Data.self) }

    func end() {
        isOver = true
        audio.finish()
    }

    /// Fresh sound for another recognition: the one that stopped took the rest with it.
    func reopen() { (sound, audio) = AsyncStream.makeStream(of: Data.self) }
}
