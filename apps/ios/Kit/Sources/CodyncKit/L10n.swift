import Foundation
import os
import Synchronization

/// Which Chinese writing the interface uses. Traditional is its own table, not a conversion of Simplified.
public enum ChineseScript: Sendable {
    case hans
    case hant
}

/// The language of this app's own interface. Stored on the device; chats and bots are not translated.
/// `zh` stays the stored name for Simplified, so a choice saved before Traditional existed still reads it.
public enum AppLanguage: String, CaseIterable, Sendable, Identifiable, Hashable {
    case system
    case zh
    case zhHant = "zh-Hant"
    case en
    case ja
    case ko
    case fr
    case de
    case es
    case ptBR = "pt-BR"
    case ru
    case it

    public var catalogName: String { self == .zh ? "zh-Hans" : rawValue }

    public static func resolved(preference: AppLanguage, languages: [String] = Locale.preferredLanguages) -> AppLanguage {
        guard preference == .system else { return preference }
        let tag = (languages.first ?? "en").lowercased().replacingOccurrences(of: "_", with: "-")
        let base = String(tag.split(separator: "-").first ?? "en")
        if base == "zh" { return systemScript(languages: languages) == .hant ? .zhHant : .zh }
        if base == "pt" { return .ptBR }
        return AppLanguage(rawValue: base).flatMap { $0 == .system ? nil : $0 } ?? .en
    }

    public var id: String { rawValue }

    public static let storageKey = "appLanguage"

    /// The App Group, so the widget extension reads the same choice the app writes.
    /// A choice saved before this was shared is copied across the first time the app looks.
    public static var defaults: UserDefaults {
        let shared = UserDefaults(suiteName: SharedStore.appGroup) ?? .standard
        if shared.string(forKey: storageKey) == nil,
           let existing = UserDefaults.standard.string(forKey: storageKey) {
            shared.set(existing, forKey: storageKey)
        }
        return shared
    }

    /// `defaults`, built once: every `L10n.tr` asks for the choice, and building the App Group's UserDefaults for each
    /// string held the main thread for seconds on a long screen (the iPhone CI's "main thread busy" hangs, 2026-12-12).
    /// The choice itself is read each time, so the widget extension follows a change the app makes while it runs.
    private static let kept = Mutex<UserDefaults>(defaults)

    /// The choice in `store`; without one, the app's own (`defaults`).
    public static func preference(in store: UserDefaults? = nil) -> AppLanguage {
        _ = LanguageUpdates.shared.revision
        if let store { return stored(in: store) }
        return kept.withLock { stored(in: $0) }
    }

    public static func setPreference(_ language: AppLanguage, in store: UserDefaults? = nil) {
        (store ?? defaults).set(language.rawValue, forKey: storageKey)
        LanguageUpdates.shared.changed()
    }

    private static func stored(in store: UserDefaults) -> AppLanguage {
        AppLanguage(rawValue: store.string(forKey: storageKey) ?? "") ?? .system
    }

    public static func systemIsChinese(languages: [String] = Locale.preferredLanguages) -> Bool {
        systemScript(languages: languages) != nil
    }

    /// `zh-Hant`, `zh-TW`, `zh-HK` and `zh-MO` read Traditional. Other Chinese locales read Simplified.
    public static func systemScript(languages: [String] = Locale.preferredLanguages) -> ChineseScript? {
        guard let id = languages.first?.lowercased().replacingOccurrences(of: "_", with: "-") else { return nil }
        guard id.hasPrefix("zh") else { return nil }
        if id.contains("hant") || id.contains("-tw") || id.contains("-hk") || id.contains("-mo") { return .hant }
        return .hans
    }

    public static func usesChinese(preference: AppLanguage, systemIsChinese: Bool) -> Bool {
        switch preference {
        case .zh, .zhHant: true
        case .en, .ja, .ko, .fr, .de, .es, .ptBR, .ru, .it: false
        case .system: systemIsChinese
        }
    }

    /// The locale the app writes dates and numbers in (`AppFormat`, SwiftUI's own): the phone's, in this language.
    public static func locale(preference: AppLanguage, system: Locale = .autoupdatingCurrent) -> Locale {
        let language = resolved(preference: preference)
        // Only when the system really speaks it: a Dutch device that picked English formats in "en".
        let speaksIt = language == resolved(preference: .system, languages: [system.identifier])
            && system.language.languageCode?.identifier == language.catalogName.split(separator: "-").first.map(String.init)
        if speaksIt { return system }
        // Another language keeps the phone's region and its 12- or 24-hour clock.
        var components = Locale.Components(locale: system)
        components.languageComponents = Locale.Language.Components(identifier: language.catalogName)
        components.languageComponents.region = components.languageComponents.region ?? system.region
        components.hourCycle = system.hourCycle
        return Locale(components: components)
    }

    /// What the language menu shows for this choice. Names of languages stay in that language.
    public static func menuTitle(_ language: AppLanguage, preference: AppLanguage, systemIsChinese: Bool) -> String {
        switch language {
        case .system: L10n.tr("Follow system", preference: preference, systemIsChinese: systemIsChinese)
        case .zh: "简体中文"
        case .zhHant: "繁體中文"
        case .en: "English"
        case .ja: "日本語"
        case .ko: "한국어"
        case .fr: "Français"
        case .de: "Deutsch"
        case .es: "Español"
        case .ptBR: "Português (Brasil)"
        case .ru: "Русский"
        case .it: "Italiano"
        }
    }
}

/// English source strings, with a Simplified or Traditional table when the app language asks for it.
public enum L10n {
    private static let log = Logger(subsystem: "com.pokai.Codync", category: "L10n")

    private static let hans = load("zh-Hans")
    private static let hant = load("zh-Hant")
    private static let ja = load("ja")
    private static let ko = load("ko")
    private static let fr = load("fr")
    private static let de = load("de")
    private static let es = load("es")
    private static let ptBR = load("pt-BR")
    private static let ru = load("ru")
    private static let it = load("it")

    /// A language's own phrases, read when it is first asked for: the notifications' extension has little memory.
    private static func catalog(_ language: AppLanguage) -> [String: String]? {
        switch language {
        case .ja: ja
        case .ko: ko
        case .fr: fr
        case .de: de
        case .es: es
        case .ptBR: ptBR
        case .ru: ru
        case .it: it
        case .zh, .zhHant, .en, .system: nil
        }
    }

    #if DEBUG
    /// Every phrase of the app's own in English, `counted`.
    public static let phrases = Set(hans.keys.map(counted))

    /// Words with each number in them as 0, and a phrase's gaps too: "2 connected" is the phrase "%d connected".
    public static func counted(_ words: String) -> String {
        words.replacing(/\{\w+\}|%(\d+\$)?[@d]|\d+([.,]\d+)*/, with: "0")
    }
    #endif

    /// A missing or malformed table is logged and left empty, so the interface stays in English.
    static func load(_ name: String) -> [String: String] {
        guard let url = Bundle.module.url(forResource: name, withExtension: "json") else {
            log.error("\(name, privacy: .public) phrases are missing from the app bundle")
            return [:]
        }
        do {
            return try JSONDecoder().decode([String: String].self, from: Data(contentsOf: url))
        } catch {
            log.error("\(name, privacy: .public) phrases failed to load: \(error, privacy: .public)")
            return [:]
        }
    }

    /// Fills a template's `{key}`s in one pass: a device named "{code}" stays as written.
    public static func fill(_ template: String, _ values: [String: String]) -> String {
        template.replacing(/\{(\w+)\}/) { match in values[String(match.1)] ?? String(match.0) }
    }

    public static func tr(
        _ key: String,
        preference: AppLanguage = AppLanguage.preference(),
        systemIsChinese: Bool = AppLanguage.systemIsChinese(),
        systemLanguages: [String] = Locale.preferredLanguages
    ) -> String {
        guard let tables = tables(preference: preference, systemIsChinese: systemIsChinese, systemLanguages: systemLanguages) else {
            return key
        }
        if let hit = phrase(key, primary: tables.primary, fallback: tables.fallback) { return hit }
        let trimmed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed == key ? key : (phrase(trimmed, primary: tables.primary, fallback: tables.fallback) ?? key)
    }

    /// Simplified, Traditional, or neither. A missing Traditional line falls back to Simplified.
    private static func tables(
        preference: AppLanguage,
        systemIsChinese: Bool,
        systemLanguages: [String]
    ) -> (primary: [String: String], fallback: [String: String])? {
        switch preference {
        case .zh: return (hans, [:])
        case .zhHant: return (hant, hans)
        case .en: return nil
        case .ja, .ko, .fr, .de, .es, .ptBR, .ru, .it: return (catalog(preference) ?? [:], [:])
        case .system:
            if !systemIsChinese {
                let resolved = AppLanguage.resolved(preference: .system, languages: systemLanguages)
                return catalog(resolved).map { ($0, [:]) }
            }
            return AppLanguage.systemScript(languages: systemLanguages) == .hant ? (hant, hans) : (hans, [:])
        }
    }

    /// One piece of a phrase key such as "Runs the official installer on {name}."
    private struct Piece {
        var literal: String?
        var token: String?
    }

    /// A phrase with slots.
    private struct Template {
        let key: String
        let pieces: [Piece]
        /// How much text it has of its own.
        let literal: Int
        /// Whether that text has several lines.
        let several: Bool
    }

    /// Phrase keys that already contain `{token}` slots, longest fixed text first.
    private static let templates: [Template] = {
        hans.keys.compactMap { key -> Template? in
            guard let pieces = parseTemplate(key) else { return nil }
            let literal = pieces.reduce(0) { $0 + ($1.literal?.count ?? 0) }
            return literal < 6 ? nil : Template(key: key, pieces: pieces, literal: literal, several: key.contains("\n"))
        }
        .sorted { $0.literal == $1.literal ? $0.key.count > $1.key.count : $0.literal > $1.literal }
    }()

    /// `{name}` and the same shape. A `{` that is not a slot makes the key unusable as a template.
    private static func parseTemplate(_ template: String) -> [Piece]? {
        var pieces: [Piece] = []
        var rest = template[...]
        while let open = rest.firstIndex(of: "{") {
            if open != rest.startIndex {
                pieces.append(Piece(literal: String(rest[..<open]), token: nil))
            }
            guard let close = rest[open...].firstIndex(of: "}") else { return nil }
            let token = String(rest[open...close])
            let name = token.dropFirst().dropLast()
            guard !name.isEmpty, name.allSatisfy({ $0.isLetter || $0.isNumber }), pieces.last?.token == nil else { return nil }
            pieces.append(Piece(literal: nil, token: token))
            rest = rest[rest.index(after: close)...]
        }
        if !rest.isEmpty { pieces.append(Piece(literal: String(rest), token: nil)) }
        return pieces.contains(where: { $0.token != nil }) ? pieces : nil
    }

    /// A text's own phrase, or the `{token}` phrase the host or a view filled in to make it. Only a phrase of several lines
    /// makes a text of several: what follows any other on the next line is another sentence.
    private static func whole(_ text: String, primary: [String: String], fallback: [String: String], depth: Int) -> String? {
        if let hit = primary[text] ?? fallback[text] { return hit }
        guard depth < 3 else { return nil }
        let several = text.contains("\n")
        for template in templates where template.several == several {
            guard let phrase = primary[template.key] ?? fallback[template.key],
                  let filled = fill(text, pieces: template.pieces, phrase: phrase, primary: primary, fallback: fallback, depth: depth)
            else { continue }
            return filled
        }
        return nil
    }

    /// How many lines of a text are looked up one by one: what has more is an agent's words or a program's output.
    private static let maxLines = 40

    /// The phrase of a text: its own, or its lines' one by one, until a phrase of several lines has all that is left
    /// (`Instructions:\n{text}`). What fills an app-owned slot is looked up the same way, two slots deep (`depth`).
    private static func phrase(_ text: String, primary: [String: String], fallback: [String: String], depth: Int = 0) -> String? {
        var shown: [String] = []
        var known = false
        var rest = text
        while true {
            let left = whole(rest, primary: primary, fallback: fallback, depth: depth)
            guard left == nil, shown.count < maxLines, let end = rest.firstIndex(of: "\n") else {
                shown.append(left ?? rest)
                return known || left != nil ? shown.joined(separator: "\n") : nil
            }
            let line = String(rest[..<end])
            let said = whole(line, primary: primary, fallback: fallback, depth: depth)
            known = known || said != nil
            shown.append(said ?? line)
            rest = String(rest[rest.index(after: end)...])
        }
    }

    /// What fills an app-owned slot: a list of phrases is translated item by item ("Name, Model"), anything else as a text.
    private static func slot(_ value: String, primary: [String: String], fallback: [String: String], depth: Int) -> String? {
        for separator in ["; ", ", "] where value.contains(separator) {
            var said: [String] = []
            let allSaid = value.components(separatedBy: separator).allSatisfy { item in
                guard let phrase = whole(item, primary: primary, fallback: fallback, depth: depth) else { return false }
                said.append(phrase)
                return true
            }
            if allSaid { return said.joined(separator: separator) }
        }
        return phrase(value, primary: primary, fallback: fallback, depth: depth)
    }

    private static let localizableSlots: Set<String> = [
        "{hint}", "{error}", "{setup}", "{kind}", "{when}", "{status}", "{reason}", "{shortcut}", "{changes}", "{tool}",
    ]
    /// Slots that only ever hold a number, so free text ("…the host service isn't installed") never fills "{count} installed".
    private static let numericSlots: Set<String> = ["{count}", "{unread}", "{cap}"]
    /// A version slot holds only a version ("2.47.0", "2.47.0-dev"), so "You have reached your limit." never fills "You have {version}.".
    private static let versionShape = #"^\d+(\.\d+)*(-[\w.]+)?$"#

    private static func fill(
        _ text: String,
        pieces: [Piece],
        phrase: String,
        primary: [String: String],
        fallback: [String: String],
        depth: Int
    ) -> String? {
        var pos = text.startIndex
        var caps: [String: String] = [:]
        for (index, piece) in pieces.enumerated() {
            if let literal = piece.literal {
                guard text[pos...].hasPrefix(literal) else { return nil }
                pos = text.index(pos, offsetBy: literal.count)
                continue
            }
            guard let token = piece.token else { return nil }
            let end: String.Index
            if let next = index + 1 < pieces.count ? pieces[index + 1].literal : nil {
                guard let found = text[pos...].range(of: next)?.lowerBound, found > pos else { return nil }
                end = found
            } else {
                guard pos < text.endIndex else { return nil }
                end = text.endIndex
            }
            let value = String(text[pos..<end])
            if numericSlots.contains(token), !value.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == "," || $0 == ".") }) { return nil }
            if token == "{version}", value.range(of: versionShape, options: .regularExpression) == nil { return nil }
            caps[token] = value
            pos = end
        }
        guard pos == text.endIndex else { return nil }
        var values: [String: String] = [:]
        for (token, value) in caps {
            // Only app-owned UI slots translate recursively; names and free text stay verbatim.
            let localizable = localizableSlots.contains(token)
            values[token] = localizable ? slot(value, primary: primary, fallback: fallback, depth: depth + 1) ?? value : value
        }
        return phrase.replacing(#/\{[A-Za-z0-9]+\}/#) { match in
            values[String(match.output)] ?? String(match.output)
        }
    }

    /// "resets 3h 20m" / "resets in 2d 6h". Compact times become "3小时20分后重置".
    public static func resetLine(_ raw: String) -> String {
        guard let time = resetRemainder(raw) else { return tr(raw) }
        let preference = AppLanguage.preference()
        guard AppLanguage.usesChinese(preference: preference, systemIsChinese: AppLanguage.systemIsChinese()) else {
            if AppLanguage.resolved(preference: preference) == .en { return raw }
            return compactTime(time) != nil
                ? tr("resets in {time}").replacingOccurrences(of: "{time}", with: time)
                : "\(tr("resets")) \(time)"
        }
        if let spoken = compactTime(time) { return spoken + tr("after reset") }
        return "\(tr("resets")) \(time)"
    }

    private static func resetRemainder(_ raw: String) -> String? {
        if raw.hasPrefix("resets in ") { return String(raw.dropFirst("resets in ".count)) }
        if raw.hasPrefix("resets ") { return String(raw.dropFirst("resets ".count)) }
        return nil
    }

    /// "3h 20m", "2d 6h", "45m". A clock time such as "Sep 26 at 12pm" stays nil.
    private static func compactTime(_ time: String) -> String? {
        var spoken = ""
        var matched = false
        for token in time.split(separator: " ") {
            guard token.count >= 2, let unit = token.last, let n = Int(token.dropLast()) else { return nil }
            let word: String
            switch unit {
            case "d": word = tr("day unit")
            case "h": word = tr("hour unit")
            case "m": word = tr("minute unit")
            default: return nil
            }
            matched = true
            if n == 0 { continue }
            spoken += "\(n)\(word)"
        }
        guard matched else { return nil }
        return spoken.isEmpty ? "0\(tr("minute unit"))" : spoken
    }
}
