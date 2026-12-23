import Foundation
import Testing
@testable import CodyncSpeech

/// A recognizer with `ids`, matching a language the way Apple's do: `zh-Hant-TW` is its `zh_TW`, or, without that one,
/// another in the same characters, and `de` its first German.
private func recognizer(_ engine: SpeechEngine, _ ids: String...) -> SpeechCatalog.Recognizer {
    let locales = ids.map(Locale.init(identifier:))
    return .init(engine, locales: { locales }, match: { asked in
        let same = locales.filter { $0.language.languageCode == asked.language.languageCode }
        return same.first { $0.region == asked.region } ?? same.first { $0.language.script == asked.language.script } ?? same.first
    })
}

private let analyzer = SpeechCatalog([
    recognizer(.speechTranscriber, "en_US", "zh_CN", "zh_TW", "de_DE"),
    recognizer(.dictationTranscriber, "en_US", "ar_SA", "zh_TW"),
])

/// What a device without SpeechTranscriber has, like a Mac with Intel: fewer languages, and no Chinese of Taiwan's.
private let olderDevice = [recognizer(.dictationTranscriber, "en_US", "yue_CN", "zh_CN", "zh_HK")]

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

/// Without Taiwan's Chinese, Apple's match for it is `zh-HK`, which is Cantonese: the mainland's Mandarin hears it, shown
/// in Traditional characters.
@Test(arguments: [
    ("zh_TW", "zh-TW", "zh_CN"), ("zh-Hant-US", "zh-TW", "zh_CN"), ("zh-CN", "zh-CN", "zh_CN"),
    ("zh-HK", "zh-HK", "zh_HK"), ("zh-Hant-MO", "zh-HK", "zh_HK"),
])
func taiwansChineseIsNotHeardAsCantonese(setting: String, id: String, locale: String) async {
    let heard = await SpeechCatalog(olderDevice).language(setting: setting)
    #expect(heard?.id == id)
    #expect(heard?.locale.identifier == locale)
    #expect(heard?.script == (id == "zh-TW" ? .traditionalChinese : nil))

    let cantonese = SpeechCatalog([recognizer(.speechTranscriber, "zh_HK"), recognizer(.dictationTranscriber, "zh_TW")])
    #expect(await cantonese.language(setting: "zh-TW")?.engine == .dictationTranscriber)
}

/// Dutch, which only newer devices have, is never heard as the phone's next language: it's heard by the Mac's older
/// recognizer, or not at all, and the settings keep showing it.
@Test func aLanguageOfNewerDevicesIsNotHeardAsAnother() async {
    let phone = SpeechCatalog(olderDevice)
    #expect(await phone.language(setting: "nl_NL", preferred: ["en-US"]) == nil)
    #expect(await phone.language(setting: nil, preferred: ["cy-GB", "nl-BE", "en-US"]) == nil)
    #expect(await phone.language(setting: nil, preferred: ["cy-GB", "en-US", "nl-BE"])?.id == "en-US")
    #expect(await phone.listed("nl_NL") == "nl-NL")

    let mac = SpeechCatalog(olderDevice + [recognizer(.speechRecognizer, "en_PH", "en_US", "nl_NL", "zh_TW")])
    #expect(await mac.language(setting: "nl_NL")?.engine == .speechRecognizer)
    #expect(await mac.language(setting: "zh_TW")?.engine == .dictationTranscriber)
    #expect(await mac.languages() == ["en-US", "nl-NL", "yue-CN", "zh-CN", "zh-HK", "zh-TW"])
}

@Test func theListHasEveryLanguageOnce() async {
    #expect(await analyzer.languages() == ["ar-SA", "de-DE", "en-US", "zh-CN", "zh-TW"])
}

/// The settings show a saved language as the listed one it's heard as; one nothing hears anymore has none.
@Test(arguments: [("zh_TW", "zh-TW"), ("zh-Hant-TW", "zh-TW"), ("ar-SA", "ar-SA"), ("wuu-CN", nil), ("", nil)] as [(String, String?)])
func theListShowsASavedLanguage(setting: String, shown: String?) async {
    #expect(await analyzer.listed(setting) == shown)
}
