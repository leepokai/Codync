#if DEBUG
import AVFoundation
import CodyncSpeech
import UIKit

/// On-device speech on a real phone with nobody speaking: the Simulator has none of Apple's recognizers. Launched with
/// `-speechCheck <file in the app's tmp>`, and `-callLanguage zh-TW` for its language, the app hears that recording as a
/// call does and prints every step with its time. How to run it: docs/features/on-device-speech.md.
@MainActor
public enum SpeechCheck {
    private static let start = ContinuousClock.now

    public static func runIfRequested() async {
        guard let name = UserDefaults.standard.string(forKey: "speechCheck") else { return }
        do {
            try await hear(URL.temporaryDirectory.appending(path: name))
        } catch {
            report("failed: \(error)")
        }
    }

    private static func hear(_ recording: URL) async throws {
        await reportLanguages()
        let speech = OnDeviceSpeech.live
        let language = try await speech.ready { report("download: \($0.line)") }
        report("ready: \(language.id), \(language.engine.rawValue) in \(language.locale.identifier)")
        // Played silently too: like a call, it keeps the app running behind others and with the phone locked.
        try AVAudioSession.sharedInstance().setCategory(.playback, options: .mixWithOthers)
        let player = try AVAudioPlayer(contentsOf: recording)
        player.volume = 0
        player.numberOfLoops = -1
        player.play()
        defer { player.stop() }
        let listener = SpeechListener(language, recognize: speech.recognize(language), pause: { OnDeviceEngine.pause }) { event in
            if case .level = event { return }
            report("\(event)")
        }
        try await Recording(recording).play(quiet: 3) { listener.hear($0, level: $1) }
        await listener.finish()
        report("done")
    }

    private static func reportLanguages() async {
        var languages: [SpeechEngine: [String]] = [:]
        for id in await SpeechCatalog.analyzer.languages() {
            guard let language = await SpeechCatalog.analyzer.language(setting: id) else { continue }
            languages[language.engine, default: []].append(id)
        }
        for (engine, ids) in languages { report("\(engine.rawValue): \(ids.count) languages, \(ids.joined(separator: " "))") }
    }

    private static func report(_ line: String) {
        // app-format-ok: a check's own printout
        let time = (ContinuousClock.now - start).formatted(.units(allowed: [.seconds], fractionalPart: .show(length: 2)))
        let isBehind = UIApplication.shared.applicationState == .background
        FileHandle.standardOutput.write(Data("SPEECH_CHECK \(time)\(isBehind ? " in background" : "") \(line)\n".utf8))
    }
}
#endif
