import Foundation

/// A phrase of the catalogs all apps share, in the Mac's language. `tools/apple-package-texts.py` puts the ones written here
/// into the app; what the helper answers the host stays English, and the apps translate it.
enum L10n {
    static func tr(_ phrase: String) -> String { Bundle.main.localizedString(forKey: phrase, value: nil, table: nil) }

    /// Puts values into the `{places}` of a translated phrase.
    static func fill(_ phrase: String, _ values: [String: String]) -> String {
        values.reduce(phrase) { $0.replacingOccurrences(of: "{\($1.key)}", with: $1.value) }
    }
}
