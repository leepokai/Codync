import Foundation
import Testing
@testable import CodyncKit

/// What the system writes for the app follows the app's language, not the phone's.
struct AppFormatTests {
    private let evening = Calendar.current.date(from: DateComponents(year: 2026, month: 10, day: 20, hour: 20, minute: 45))!

    @Test func datesAndNumbersAreWrittenInTheAppsLanguage() {
        let german = AppLanguage.locale(preference: .de, system: Locale(identifier: "en_GB"))
        #expect(AppFormat.date(evening, locale: german) == "20. Okt. 2026")
        #expect(AppFormat.weekday(evening, locale: german) == "Dienstag")
        #expect(AppFormat.ago(Date.now.addingTimeInterval(-300), locale: german) == "vor 5 Minuten")
        let chinese = AppLanguage.locale(preference: .zhHant, system: Locale(identifier: "en_US"))
        #expect(AppFormat.dateTime(evening, locale: chinese) == "2026年10月20日 晚上8:45")
        #expect(AppFormat.monthDay(evening, locale: chinese) == "10月20日")
        #expect(AppFormat.weekday(evening, .abbreviated, locale: chinese) == "週二")
        #expect(AppFormat.number(2000, locale: chinese) == "2,000")
    }

    @Test func anotherLanguageKeepsThePhonesRegionAndClock() {
        #expect(AppFormat.time(evening, locale: AppLanguage.locale(preference: .zhHant, system: Locale(identifier: "en_GB"))) == "20:45")
        #expect(AppFormat.time(evening, locale: AppLanguage.locale(preference: .zhHant, system: Locale(identifier: "en_US@hours=h23"))) == "20:45")
        #expect(AppLanguage.locale(preference: .de, system: Locale(identifier: "zh_TW")).region?.identifier == "TW")
    }

    @Test func thePhonesOwnLanguageKeepsAllOfItsSettings() {
        let british = Locale(identifier: "en_GB@hours=h12")
        #expect(AppLanguage.locale(preference: .en, system: british) == british)
        #expect(AppLanguage.locale(preference: .en, system: Locale(identifier: "nl_NL")).language.languageCode == .english)
    }

    @Test func howLongSomethingTookShowsItsTwoLargestUnits() {
        let english = Locale(identifier: "en_US")
        #expect([0, 45, 185, 7500, 7265].map { AppFormat.length(seconds: $0, locale: english) } == ["0s", "45s", "3m 5s", "2h 5m", "2h 1m"])
        #expect(AppFormat.length(seconds: 185, locale: Locale(identifier: "zh_TW")) == "3分5秒")
    }

    @Test func sizesSayKBAsTheOtherAppsDo() {
        #expect(AppFormat.size(2048, locale: Locale(identifier: "en_US")) == "2 KB")
        #expect(AppFormat.size(Int64(3_250_000), locale: Locale(identifier: "de_DE")) == "3,2 MB")
    }
}
