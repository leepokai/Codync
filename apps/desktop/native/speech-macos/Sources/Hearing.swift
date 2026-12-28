import AVFoundation
import CodyncSpeech
import Foundation

/// One dictation, or a call's listening from one reply to the next: the language, the user's permission and the model,
/// then the microphone, whose words it writes as events (apps/desktop/src/shared/speech.ts, `SpeechEvent`):
///   {"type":"preparing","engine":"speech_transcriber","language":"zh-TW","share":0.42}  the model is on its way; no
///                                          share until that's known
///   {"type":"started","engine":"speech_transcriber"}    what's said is heard from here on
///   {"type":"level","value":0.3}           how loud it is, 0…1
///   {"type":"heard","text":"Run the"}      what's being said; its last words may still change
///   {"type":"said","text":"Run the tests."}   all of it, after the pause or at the end
///   {"type":"last_words_missing"}          the recognizer never gave the last words of what's being said
///   {"type":"error","kind":"offline"}      why nothing more comes (`SpeechFailure`)
@MainActor
final class Hearing {
    private let recognizers: Recognizers
    private let microphone: Microphone
    private let write: ([String: Any]) -> Void
    private let onEnd: () -> Void
    private var preparing: Task<Void, any Error>?
    private var listener: SpeechListener?

    init(_ recognizers: Recognizers, _ microphone: Microphone, write: @escaping ([String: Any]) -> Void, onEnd: @escaping () -> Void) {
        self.recognizers = recognizers
        self.microphone = microphone
        self.write = write
        self.onEnd = onEnd
    }

    /// Hears until `finish()`, or it fails. `setting`: the call settings' language, the system's without one.
    func start(in setting: String?, pause: TimeInterval?) async {
        do {
            guard await microphone.allowed() else { throw SpeechFailure.microphoneAccess }
            guard let language = await recognizers.catalog.language(setting: setting) else { throw SpeechFailure.language }
            guard await recognizers.allowed(language) else { throw SpeechFailure.speechAccess }
            try await prepare(language)
            listen(to: language, pause: pause)
        } catch let failure as SpeechFailure {
            fail(failure)
        } catch {
            // The download was cancelled.
            onEnd()
        }
    }

    /// No more is said: closes the microphone, and ends once the last words are out.
    func finish() {
        microphone.close()
        guard let listener else { return onEnd() }
        Task {
            await listener.finish()
            onEnd()
        }
    }

    /// Stops the model's download; without one, ends right away.
    func cancel() {
        guard let preparing else { return onEnd() }
        preparing.cancel()
    }

    private func prepare(_ language: SpeechLanguage) async throws {
        let preparing = Task { [recognizers, write] in
            try await recognizers.prepare(language) { share in
                var event: [String: Any] = ["type": "preparing", "engine": language.engine.rawValue, "language": language.id]
                event["share"] = share
                write(event)
            }
        }
        self.preparing = preparing
        defer { self.preparing = nil }
        try await preparing.value
    }

    private func listen(to language: SpeechLanguage, pause: TimeInterval?) {
        let listener = SpeechListener(language, recognize: recognizers.recognize(language), longest: recognizers.longest(language),
                                      pause: { pause }) { [weak self] event in
            switch event {
            case .started: self?.write(["type": "started", "engine": language.engine.rawValue])
            case .level(let level): self?.write(["type": "level", "value": Double(level)])
            case .heard(let text): self?.write(["type": "heard", "text": text])
            case .said(let text): self?.write(["type": "said", "text": text])
            case .lastWordsMissing: self?.write(["type": "last_words_missing"])
            case .failed(let failure): self?.fail(failure)
            }
        }
        self.listener = listener
        do {
            try microphone.open({ listener.hear($0, level: $1) }, { [weak self] in self?.fail(.microphone) })
        } catch {
            fail(.microphone)
        }
    }

    private func fail(_ failure: SpeechFailure) {
        listener?.cancel()
        microphone.close()
        write(["type": "error", "kind": failure.rawValue])
        onEnd()
    }
}
