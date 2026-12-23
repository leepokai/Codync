import AVFoundation
import CodyncSpeech
import Foundation

/// Where the sound comes from: 16 kHz mono PCM16 and its level, 0…1.
@MainActor
struct Microphone {
    /// Whether the user lets the app record.
    var allowed: @MainActor () async -> Bool
    /// `onLost`: it's gone for good (unplugged, with no other).
    var open: @MainActor (_ heard: @escaping @Sendable (Data, Float) -> Void, _ onLost: @escaping @MainActor () -> Void) throws -> Void
    var close: @MainActor () -> Void

    /// The Mac's.
    static var mac: Microphone {
        let engine = AVAudioEngine()
        var isOpen = false
        return Microphone(
            allowed: { await AVCaptureDevice.requestAccess(for: .audio) },
            open: { heard, onLost in
                isOpen = true
                // Another microphone (AirPods) stops the engine: it goes on with that one. Closing it changes AirPods as
                // well, back to music: that doesn't open it again.
                let goOn: @MainActor () -> Void = {
                    guard isOpen, !engine.isRunning else { return }
                    do { try engine.startMicrophone(heard) } catch { onLost() }
                }
                NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) { _ in
                    MainActor.assumeIsolated { goOn() }
                }
                try engine.startMicrophone(heard)
            },
            close: {
                isOpen = false
                engine.stopMicrophone()
            })
    }

    /// A recording instead (`CODYNC_SPEECH_AUDIO`), then silence: for checks of the packaged app on a Mac nobody speaks to.
    static func playing(_ recording: Recording) -> Microphone {
        var player: Task<Void, any Error>?
        return Microphone(
            allowed: { true },
            open: { heard, _ in player = Task { try await recording.play(quiet: .infinity, into: heard) } },
            close: { player?.cancel() })
    }
}
