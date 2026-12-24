#if DEBUG
import CodyncKit
import Foundation

/// The story in long words, where `CODYNC_UI_LONG_WORDS` names the file that says how: every name, title, path and
/// command a person or an agent gave, as long as one could be. The same for every app
/// (docs/reference/fixtures/long-words.json).
struct LongWords: Decodable, Sendable {
    struct Kind: Decodable, Sendable {
        let more: String
        let fields: Set<String>
    }

    static let current = ProcessInfo.processInfo.environment["CODYNC_UI_LONG_WORDS"].map { path in
        do {
            return try JSONDecoder().decode(Self.self, from: Data(contentsOf: URL(filePath: path)))
        } catch {
            fatalError("Can't read the long words \(path): \(error)") // interface-text-ok: only a screenshot run has some
        }
    }

    let words: Kind
    let paths: Kind

    /// What a computer says, as the app hears it. A map of texts (a conversation's counterparts) keeps its field's kind
    /// for its values, and a file its ending, which says how it opens.
    func lengthen(_ said: JSONValue, field: String = "") -> JSONValue {
        switch said {
        case let .string(text):
            guard let more = [words, paths].first(where: { $0.fields.contains(field) })?.more, !text.isEmpty, !text.contains(more) else { return said }
            return .string(text.replacing(/(\.[a-zA-Z]\w{1,3})?$/, maxReplacements: 1) { more + $0.output.0 })
        case let .array(items): return .array(items.map { lengthen($0, field: field) })
        case let .object(fields):
            return .object(Dictionary(uniqueKeysWithValues: fields.map { ($0, lengthen($1, field: field == "counterparts" ? field : $0)) }))
        default: return said
        }
    }

    /// What the app asks a computer, in the story's own words.
    func shorten(_ asked: JSONValue) -> JSONValue {
        switch asked {
        case let .string(text): .string([words, paths].reduce(text) { $0.replacingOccurrences(of: $1.more, with: "") })
        case let .array(items): .array(items.map(shorten))
        case let .object(fields): .object(fields.mapValues(shorten))
        default: asked
        }
    }
}
#endif
