import Foundation
import Testing
@testable import ScreenLink

/// `host/crates/screen-protocol`, whose Rust types wrote the schema and read every fixture.
private func protocolFile(_ name: String) throws -> Any {
    let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(path: "../../..")
    let file = root.appending(path: "host/crates/screen-protocol/\(name)").standardized
    return try JSONSerialization.jsonObject(with: Data(contentsOf: file))
}

private func fixtures(_ kind: String, _ method: String) throws -> [[String: Any]] {
    let all = try #require(protocolFile("fixtures.json") as? [[String: Any]])
    let params = all.compactMap { $0[kind] as? [String: Any] }
        .filter { $0["method"] as? String == method }
        .compactMap { $0["params"] as? [String: Any] }
    return try #require(params.isEmpty ? nil : params)
}

/// As much of JSON Schema as `schema.json` uses.
private struct Schema {
    private let defs: [String: Any]

    init() throws {
        let file = try #require(protocolFile("schema.json") as? [String: Any])
        defs = try #require(file["$defs"] as? [String: Any])
    }

    func accepts(_ value: Any, as name: String) -> Bool { accepts(value, ["$ref": "#/$defs/\(name)"]) }

    private func accepts(_ value: Any, _ schema: Any) -> Bool {
        guard let schema = schema as? [String: Any] else { return schema as? Bool ?? false }
        if let ref = schema["$ref"] as? String {
            guard let def = defs[String(ref.dropFirst("#/$defs/".count))] else { return false }
            return accepts(value, def)
        }
        if let variants = schema["oneOf"] as? [Any] {
            return variants.count { accepts(value, $0) } == 1
        }
        if let const = schema["const"] as? String { return value as? String == const }
        if let names = schema["enum"] as? [String] { return (value as? String).map(names.contains) ?? false }
        let types = schema["type"] as? [String] ?? (schema["type"] as? String).map { [$0] } ?? []
        guard types.isEmpty || types.contains(where: { matches(value, $0) }) else { return false }
        if let items = schema["items"], let list = value as? [Any] {
            return list.allSatisfy { accepts($0, items) }
        }
        guard let object = value as? [String: Any] else { return true }
        let fields = schema["properties"] as? [String: Any] ?? [:]
        let required = schema["required"] as? [String] ?? []
        return required.allSatisfy { object[$0] != nil }
            && object.allSatisfy { key, value in
                fields[key].map { accepts(value, $0) } ?? (schema["additionalProperties"] as? Bool != false)
            }
    }

    private func matches(_ value: Any, _ type: String) -> Bool {
        let isBool = (value as? NSNumber).map { CFGetTypeID($0) == CFBooleanGetTypeID() } ?? false
        return switch type {
        case "object": value is [String: Any]
        case "array": value is [Any]
        case "string": value is String
        case "boolean": isBool
        case "number": value is NSNumber && !isBool
        case "integer": !isBool && (value as? NSNumber).map { $0.doubleValue == $0.doubleValue.rounded() } ?? false
        case "null": value is NSNull
        default: false
        }
    }
}

private func notification(_ method: String, _ params: [String: Any]) -> [String: Any] {
    ["method": method, "params": params]
}

@Test func theSchemaTakesEveryFixtureAndNothingElse() throws {
    let schema = try Schema()
    for fixture in try #require(protocolFile("fixtures.json") as? [[String: Any]]) {
        let name = fixture["name"] as? String ?? ""
        if let message = fixture["notification"] { #expect(schema.accepts(message, as: "Notification"), "\(name)") }
        if let message = fixture["request"] { #expect(schema.accepts(message, as: "Request"), "\(name)") }
    }
    #expect(!schema.accepts(notification("refused", ["reason": "not_ours"]), as: "Notification"))
    #expect(!schema.accepts(notification("refused", ["reason": "bogus", "count": 1]), as: "Notification"))
    #expect(!schema.accepts(notification("refused", ["reason": "not_ours", "count": 1, "new": 1]), as: "Notification"))
}

@Test func whatThisHelperSendsIsTheProtocols() throws {
    let schema = try Schema()
    for candidate: SessionCandidate in [
        .candidate(sdp: "candidate:1 1 UDP 1 192.0.2.1 5000 typ host", index: 0, mid: "0"),
        .candidate(sdp: "candidate:1 1 UDP 1 192.0.2.1 5000 typ host", index: 1, mid: nil),
        .complete,
    ] {
        let params: [String: Any] = ["session": "s", "candidate": candidate.json]
        #expect(schema.accepts(notification("candidate", params), as: "Notification"))
    }
    for reason in [PeerRefusal.unidentified, .wrongSignature] {
        #expect(schema.accepts(notification("refused", ["reason": reason.rawValue, "count": 1]), as: "Notification"))
    }
}

@Test func theHostsRequestsReadAsTheyWereMeant() throws {
    for params in try fixtures("request", "answer") + fixtures("request", "tune") {
        let encoding = Encoding(params)
        #expect(encoding.maxBitrate == params["maxBitrateBps"] as? Int)
        #expect(encoding.maxFramerate == params["maxFramerate"] as? Int)
        #expect(encoding.maxLongEdge ?? 0 == params["maxLongEdge"] as? Double)
    }
    for params in try fixtures("request", "candidate") {
        let wire = try #require(params["candidate"] as? [String: Any])
        #expect(try NSDictionary(dictionary: SessionCandidate(json: wire).json) == NSDictionary(dictionary: wire))
    }
}
