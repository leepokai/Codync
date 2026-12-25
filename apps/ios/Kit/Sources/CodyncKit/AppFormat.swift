import Foundation

/// What the system writes for the app (dates, times, numbers, sizes), in the app's own language: left to itself it writes
/// them in the phone's, so everything it writes names a locale (`app-format`, tools/repo-lint.mjs).
public enum AppFormat {
    /// The app's language with the phone's region and clock.
    public static var locale: Locale { AppLanguage.locale(preference: AppLanguage.preference()) }

    /// Oct 20, 2026
    public static func date(_ date: Date, locale: Locale = locale) -> String {
        date.formatted(Date.FormatStyle(date: .abbreviated, time: .omitted, locale: locale))
    }

    /// 3:45 PM
    public static func time(_ date: Date, locale: Locale = locale) -> String {
        date.formatted(Date.FormatStyle(date: .omitted, time: .shortened, locale: locale))
    }

    /// Oct 20, 2026 at 3:45 PM
    public static func dateTime(_ date: Date, locale: Locale = locale) -> String {
        date.formatted(Date.FormatStyle(date: .abbreviated, time: .shortened, locale: locale))
    }

    /// Oct 20
    public static func monthDay(_ date: Date, locale: Locale = locale) -> String {
        date.formatted(.dateTime.month(.abbreviated).day().locale(locale))
    }

    /// Wednesday, or Wed when abbreviated.
    public static func weekday(_ date: Date, _ width: Date.FormatStyle.Symbol.Weekday = .wide, locale: Locale = locale) -> String {
        date.formatted(.dateTime.weekday(width).locale(locale))
    }

    /// 5 minutes ago, yesterday
    public static func ago(_ date: Date, locale: Locale = locale) -> String {
        date.formatted(.relative(presentation: .named).locale(locale))
    }

    /// How long something took: 45s, 3m 5s, 2h 5m.
    public static func length(seconds: Int64, locale: Locale = locale) -> String {
        let units: Set<Duration.UnitsFormatStyle.Unit> = seconds < 3600 ? [.minutes, .seconds] : [.hours, .minutes]
        return Duration.seconds(seconds).formatted(.units(allowed: units, width: .narrow, fractionalPart: .hide(rounded: .down)).locale(locale))
    }

    /// 2,000
    public static func number(_ value: Int, locale: Locale = locale) -> String {
        value.formatted(.number.locale(locale))
    }

    /// 3.2 MB
    public static func size(_ bytes: some BinaryInteger, locale: Locale = locale) -> String {
        // KB, as Apple's own apps and Codync's others write it.
        Int64(bytes).formatted(.byteCount(style: .file).locale(locale)).replacingOccurrences(of: "kB", with: "KB")
    }
}
