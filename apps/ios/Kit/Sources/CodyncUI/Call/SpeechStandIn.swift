#if DEBUG
import CodyncSpeech
import Foundation

/// What UI tests put in place of the microphone and Apple's recognizers (`-speechStandIn words|download|offline|language`
/// at launch, Debug builds only): the Simulator runs none of the recognizers, and the Mac under it may have no microphone.
enum SpeechStandIn: String {
    /// Someone says `said` when the microphone first opens.
    case words
    /// The language's model is on its way, and stays at 42% until that's stopped.
    case download
    /// The model isn't here, and there's no internet to get it.
    case offline
    /// The phone can't hear the language.
    case language

    static let current = UserDefaults.standard.string(forKey: "speechStandIn").flatMap(SpeechStandIn.init(rawValue:))

    private static let said = "Run the tests again." // interface-text-ok: what a test says into the microphone
    /// The microphone that is open.
    @MainActor private static var microphone: Task<Void, Never>?
    /// Said once per launch: a call opens the microphone again after each reply, and would go on talking to the bot.
    @MainActor private static var hasSpoken = false

    var speech: OnDeviceSpeech {
        OnDeviceSpeech(
            language: { self == .language ? nil : SpeechLanguage(id: "en-US", engine: .speechTranscriber) },
            prepare: { _, downloading in
                switch self {
                case .words, .language: break
                case .offline: throw SpeechFailure.offline
                case .download:
                    downloading(0.42)
                    try await Task.sleep(for: .seconds(3600)) // sleep-ok: until it's stopped
                }
            },
            recognize: { _ in Self.recognize })
    }

    /// Two seconds of voice, the first time, then a minute of quiet.
    @MainActor func speak(to heard: @escaping @Sendable (Data, Float) -> Void) {
        let speaks = !Self.hasSpoken
        Self.hasSpoken = true
        Self.microphone?.cancel()
        Self.microphone = Task {
            for tenth in 0..<620 where !Task.isCancelled {
                let isVoice = speaks && (2..<22).contains(tenth)
                // Louder and softer, as a voice is.
                let level: Float = [0.55, 0.75, 0.4, 0.65, 0.8, 0.5, 0.35][tenth % 7]
                heard(Data(repeating: isVoice ? 1 : 0, count: MicTap.bytesPerSecond / 10), isVoice ? level : 0)
                try? await Task.sleep(for: .milliseconds(100)) // sleep-ok: as fast as it's said
            }
        }
    }

    /// Hears `said` in the voice: its first words as they come, all of them once the voice or the sound ends.
    @Sendable private static func recognize(_ sound: AsyncStream<Data>) -> AsyncThrowingStream<SpeechResult, any Error> {
        AsyncThrowingStream { results in
            let hearing = Task {
                var voiced = 0
                for await pcm in sound where pcm.first == 1 {
                    voiced += 1
                    let words = said.split(separator: " ").prefix(voiced / 5).joined(separator: " ")
                    results.yield(SpeechResult(text: words, isFinal: false))
                }
                if voiced > 0 { results.yield(SpeechResult(text: said, isFinal: true)) }
                results.finish()
            }
            results.onTermination = { _ in hearing.cancel() }
        }
    }
}
#endif
