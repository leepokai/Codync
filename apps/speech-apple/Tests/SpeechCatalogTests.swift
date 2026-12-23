import Foundation
import Testing
@testable import CodyncSpeech

/// A recognizer with `ids`, matching a language the way Apple's do: `zh-Hant-TW` is its `zh_TW`, `de` its first German.
private func recognizer(_ engine: SpeechEngine, _ ids: String...) -> SpeechCatalog.Recognizer {
    let locales = ids.map(Locale.init(identifier:))
    return .init(engine, locales: { locales }, match: { asked in
        let same = locales.filter { $0.language.languageCode == asked.language.languageCode }
        return same.first { $0.region == asked.region } ?? same.first
    })
}

private let analyzer = SpeechCatalog([
    recognizer(.speechTranscriber, "en_US", "zh_CN", "zh_TW", "de_DE"),
    recognizer(.dictationTranscriber, "en_US", "ar_SA", "zh_TW"),
])

/// The newest model hears the languages it has, the system dictation's models the others.
@Test func theFirstRecognizerWithTheLanguageHearsIt() async {
    let english = await analyzer.language(setting: "en-US")
    #expect(english?.engine == .speechTranscriber)
    let arabic = await analyzer.language(setting: "ar-SA")
    #expect(arabic?.engine == .dictationTranscriber)
    #expect(arabic?.id == "ar-SA")
}

/// A language saved by an earlier version, in either spelling, still counts; one nothing hears anymore (上海話, wuu-CN)
/// gives way to the phone's own languages, in their order, not to English (#321).
@Test(arguments: [
    ("zh_TW", ["en-US"], "zh-TW"), ("zh-TW", ["en-US"], "zh-TW"), ("zh-Hant-TW", ["en-US"], "zh-TW"),
    ("wuu-CN", ["zh-Hant-TW", "en-US"], "zh-TW"), ("", ["de-DE", "en-US"], "de-DE"),
    (nil, ["xx-YY", "ar-SA"], "ar-SA"),
] as [(String?, [String], String)])
func theLanguageHeard(setting: String?, preferred: [String], heard: String) async {
    #expect(await analyzer.language(setting: setting, preferred: preferred)?.id == heard)
}

/// Taiwan's Chinese is heard by the model's Simplified twin and converted, where the recognizer has that twin.
@Test func traditionalChineseIsHeardAsSimplifiedAndConverted() async {
    let taiwan = await analyzer.language(setting: "zh-TW")
    #expect(taiwan?.locale.identifier == "zh_CN")
    #expect(taiwan?.script == .traditionalChinese)
    let china = await analyzer.language(setting: "zh-CN")
    #expect(china?.locale.identifier == "zh_CN")
    #expect(china?.script == .simplifiedChinese)

    let withoutTwin = SpeechCatalog([recognizer(.speechTranscriber, "zh_TW")])
    #expect(await withoutTwin.language(setting: "zh-TW")?.locale.identifier == "zh_TW")
    let dictation = SpeechCatalog([recognizer(.dictationTranscriber, "zh_TW", "zh_CN")])
    let dictated = await dictation.language(setting: "zh-TW")
    #expect(dictated?.locale.identifier == "zh_TW")
    #expect(dictated?.script == nil)
}

@Test func theListHasEveryLanguageOnce() async {
    #expect(await analyzer.languages() == ["ar-SA", "de-DE", "en-US", "zh-CN", "zh-TW"])
}

/// The settings show a saved language as the listed one it's heard as; one nothing hears anymore has none.
@Test(arguments: [("zh_TW", "zh-TW"), ("zh-Hant-TW", "zh-TW"), ("ar-SA", "ar-SA"), ("wuu-CN", nil), ("", nil)] as [(String, String?)])
func theListShowsASavedLanguage(setting: String, shown: String?) async {
    #expect(await analyzer.listed(setting) == shown)
}
