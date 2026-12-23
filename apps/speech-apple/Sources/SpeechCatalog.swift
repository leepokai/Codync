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
}

extension SpeechLanguage {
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

        /// Chinese in Traditional characters, and the same speech in Simplified ones.
        private static let twins = ["zh-TW": "zh-CN", "zh-HK": "yue-CN"]

        /// The languages it hears, as `SpeechLanguage.id`s.
        fileprivate func languages() async -> Set<String> {
            let own = Set(await locales().map { $0.identifier(.bcp47) })
            return own.union(Self.twins.filter { own.contains($0.value) }.keys)
        }

        /// `asked` as this recognizer hears it, nil when it hasn't the language.
        fileprivate func language(_ asked: Locale) async -> SpeechLanguage? {
            // Where a recognizer hasn't Taiwan's Chinese (DictationTranscriber on a Mac with Intel), Apple's match for it may
            // be the other one in Traditional characters: `zh-HK`, which is Cantonese.
            let taiwans = asked.isTaiwansChinese ? "zh-TW" : nil
            guard let heard = await match(taiwans.map(Locale.init(identifier:)) ?? asked) else { return nil }
            let id = taiwans ?? heard.identifier(.bcp47)
            let hasIt = heard.identifier(.bcp47) == id
            // SpeechTranscriber writes Traditional Chinese by swapping its Simplified characters one by one, which gets
            // those with two forms wrong (隻是, 字典裏): its Simplified twin hears the same words, for SpeechScript to convert.
            if engine == .speechTranscriber || !hasIt, let twin = await twin(of: id) {
                return SpeechLanguage(id: id, engine: engine, locale: twin, script: .traditionalChinese)
            }
            guard hasIt else { return nil }
            let script = engine == .speechTranscriber ? SpeechScript(writtenIn: heard) : nil
            return SpeechLanguage(id: id, engine: engine, locale: heard, script: script)
        }

        /// Only a locale the recognizer names itself is safe to ask for: any other ends the process.
        private func twin(of id: String) async -> Locale? {
            guard let simplified = Self.twins[id], let twin = await match(Locale(identifier: simplified)) else { return nil }
            return twin.identifier(.bcp47) == simplified ? twin : nil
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

    /// Asks `other` for the languages these recognizers lack.
    public func then(_ other: Recognizer) -> SpeechCatalog {
        SpeechCatalog(recognizers + [other])
    }

    /// The language to hear: the one picked in the call settings (`setting`, empty for the system's), else the first of
    /// the system's that a recognizer has. `Locale.current` comes last: an app whose only bundle localization is English
    /// has it English on any device (#321). Nil when it's one that takes a newer device.
    public func language(setting: String?, preferred: [String] = Locale.preferredLanguages) async -> SpeechLanguage? {
        let picked = [setting].compactMap(\.self).filter { !$0.isEmpty }
        for id in picked + preferred + [Locale.current.identifier] {
            if let language = await language(heardAs: id) { return language }
            // Heard as the next language, it would come out as nonsense.
            if Self.takesNewerDevice(id) { return nil }
        }
        return nil
    }

    /// How the settings show a saved language: as the one of `languages()` it's heard as, however it's written (`zh_TW`),
    /// or as itself when it takes a newer device. Nil for the system's language: an empty setting, or one no recognizer
    /// has anymore.
    public func listed(_ setting: String) async -> String? {
        if setting.isEmpty { return nil }
        if let language = await language(heardAs: setting) { return language.id }
        return Self.takesNewerDevice(setting) ? Locale(identifier: setting).identifier(.bcp47) : nil
    }

    private func language(heardAs id: String) async -> SpeechLanguage? {
        for recognizer in recognizers {
            if let language = await recognizer.language(Locale(identifier: id)) { return language }
        }
        return nil
    }

    /// Every language a recognizer has, as `SpeechLanguage.id`s: one that an earlier recognizer hears as another of its
    /// own isn't one to pick (`en-PH`, heard as `en-US`).
    public func languages() async -> [String] {
        var ids = Set<String>()
        for recognizer in recognizers {
            for id in await recognizer.languages().subtracting(ids) where await language(heardAs: id)?.id == id { ids.insert(id) }
        }
        return ids.sorted()
    }

    /// The languages that DictationTranscriber has only on a device that also has SpeechTranscriber: a Mac with Intel lacks
    /// them, whatever its system. The recognizer before both, SFSpeechRecognizer, had them everywhere.
    private static let onNewerDevices: Set<Locale.LanguageCode> = [
        "ca", "cs", "da", "el", "fi", "he", "hi", "hr", "hu", "id", "ms", "nb", "nl", "no", "pl", "ro", "sk", "sv", "th", "uk", "vi",
    ]

    private static func takesNewerDevice(_ id: String) -> Bool {
        Locale(identifier: id).language.languageCode.map(onNewerDevices.contains) ?? false
    }
}

private extension Locale {
    /// Mandarin in Traditional characters, wherever it's asked for (`zh-Hant-US`): in Hong Kong and Macao they're Cantonese.
    var isTaiwansChinese: Bool {
        language.languageCode == .chinese && language.script == .hanTraditional && region != .hongKong && region != .macao
    }
}
