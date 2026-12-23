import Foundation
import Speech

/// A language to hear, and the recognizer that hears it.
public struct SpeechLanguage: Equatable, Sendable {
    /// The language as the settings list and keep it (BCP 47): `zh-TW`.
    public let id: String
    public let engine: SpeechEngine
    /// The locale the recognizer is asked for.
    public let locale: Locale
    let script: SpeechScript?

    init(id: String, engine: SpeechEngine, locale: Locale, script: SpeechScript?) {
        self.id = id
        self.engine = engine
        self.locale = locale
        self.script = script
    }

    /// One whose words are shown as the recognizer writes them.
    public init(id: String, engine: SpeechEngine) {
        self.init(id: id, engine: engine, locale: Locale(identifier: id), script: nil)
    }
}

/// The languages Apple's recognizers hear on this device.
public struct SpeechCatalog: Sendable {
    /// One recognizer: its languages, and its own locale for one asked for (`zh-Hant-TW` is its `zh_TW`), nil when it
    /// hasn't the language.
    public struct Recognizer: Sendable {
        let engine: SpeechEngine
        let locales: @Sendable () async -> [Locale]
        let match: @Sendable (Locale) async -> Locale?

        public init(_ engine: SpeechEngine, locales: @escaping @Sendable () async -> [Locale],
                    match: @escaping @Sendable (Locale) async -> Locale?) {
            self.engine = engine
            self.locales = locales
            self.match = match
        }

        /// SpeechTranscriber writes Traditional Chinese by swapping its Simplified characters one by one, which gets those
        /// with two forms wrong (隻是, 字典裏). Its Simplified twin hears the same words, and `SpeechScript` converts them.
        private static let twins = ["zh-TW": "zh-CN", "zh-HK": "yue-CN"]

        /// `heard` is one of the recognizer's own locales.
        fileprivate func language(_ heard: Locale) async -> SpeechLanguage {
            let id = heard.identifier(.bcp47)
            guard engine == .speechTranscriber else { return SpeechLanguage(id: id, engine: engine, locale: heard, script: nil) }
            if let simplified = Self.twins[id] {
                // Only a locale the recognizer names itself is safe to ask for: any other ends the process.
                let twin = await match(Locale(identifier: simplified))
                let locale = twin?.identifier(.bcp47) == simplified ? twin : nil
                return SpeechLanguage(id: id, engine: engine, locale: locale ?? heard, script: .traditionalChinese)
            }
            let script: SpeechScript? = switch heard.language.languageCode {
            case .chinese, .cantonese: .simplifiedChinese
            case .japanese: .japanese
            default: nil
            }
            return SpeechLanguage(id: id, engine: engine, locale: heard, script: script)
        }
    }

    private let recognizers: [Recognizer]

    /// `recognizers`: the first one that has a language hears it.
    public init(_ recognizers: [Recognizer]) {
        self.recognizers = recognizers
    }

    /// `SpeechTranscriber` where the device has it, then `DictationTranscriber`.
    @available(macOS 26, *)
    public static var analyzer: SpeechCatalog {
        let dictation = Recognizer(.dictationTranscriber, locales: { await DictationTranscriber.supportedLocales },
                                   match: { await DictationTranscriber.supportedLocale(equivalentTo: $0) })
        guard SpeechTranscriber.isAvailable else { return SpeechCatalog([dictation]) }
        return SpeechCatalog([
            Recognizer(.speechTranscriber, locales: { await SpeechTranscriber.supportedLocales },
                       match: { await SpeechTranscriber.supportedLocale(equivalentTo: $0) }),
            dictation,
        ])
    }

    /// The language to hear: the one picked in the call settings (`setting`, empty for the system's), else the first of
    /// the system's that a recognizer has. `Locale.current` comes last: an app whose only bundle localization is English
    /// has it English on any device (#321).
    public func language(setting: String?, preferred: [String] = Locale.preferredLanguages) async -> SpeechLanguage? {
        let picked = [setting].compactMap(\.self).filter { !$0.isEmpty }
        for id in picked + preferred + [Locale.current.identifier] {
            if let language = await language(heardAs: id) { return language }
        }
        return nil
    }

    /// The one of `languages()` that a saved setting is heard as, however it's written (`zh_TW`); nil for the system's
    /// language: an empty setting, or one no recognizer has anymore.
    public func listed(_ setting: String) async -> String? {
        setting.isEmpty ? nil : await language(heardAs: setting)?.id
    }

    private func language(heardAs id: String) async -> SpeechLanguage? {
        for recognizer in recognizers {
            guard let heard = await recognizer.match(Locale(identifier: id)) else { continue }
            return await recognizer.language(heard)
        }
        return nil
    }

    /// Every language a recognizer has, as `SpeechLanguage.id`s.
    public func languages() async -> [String] {
        var ids = Set<String>()
        for recognizer in recognizers { ids.formUnion(await recognizer.locales().map { $0.identifier(.bcp47) }) }
        return ids.sorted()
    }
}
