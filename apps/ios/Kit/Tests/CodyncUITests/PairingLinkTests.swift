import CryptoKit
import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

private func link(name: String = "Office Mac", urls: [String] = ["http://192.168.1.5:7433"], cloud: String? = nil) throws -> Pairing {
    let key = Curve25519.Signing.PrivateKey().publicKey.rawRepresentation
    let id = RelayCrypto.computerId(signKey: key)
    return Pairing(computer: Computer(id: id, name: name, signKey: key.base64URL, urls: urls, cloud: cloud.flatMap(URL.init)), code: Data(count: 16).base64URL)
}

/// A link opened from outside the app only asks. Cancel leaves nothing behind; a second link can't change the question.
@MainActor @Test func aPairingLinkWaitsForTheAnswer() throws {
    let suite = "PairingLink.\(UUID().uuidString)"
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let accounts = AccountStore(storage: SharedStore.Context(accountID: nil, suite: suite), cloud: nil)
    defer { accounts.retire() }
    let first = try link()
    let second = try link(name: "Another")

    accounts.askToPair(first)
    #expect(accounts.pairingLink == first)
    #expect(accounts.computers.isEmpty)
    accounts.askToPair(second)
    #expect(accounts.pairingLink == first)

    #expect(accounts.answerPairingLink(.cancel) == nil)
    #expect(accounts.pairingLink == nil)
    #expect(accounts.computers.isEmpty)

    accounts.askToPair(second)
    #expect(accounts.answerPairingLink(.pair) == second)
    #expect(accounts.answerPairingLink(.pair) == nil, "one answer pairs once")
}

/// The question says where the link points: a few direct hosts, then the relay.
@Test func aPairingLinkSaysWhereItPoints() throws {
    #expect(try link(urls: ["http://192.168.1.5:7433", "http://192.168.1.5:7434"], cloud: "https://api.codync.dev").places == "192.168.1.5, Cloudflare")
    #expect(try link(urls: [], cloud: "https://relay.example.com").places == "relay.example.com")
    #expect(try link(urls: (1...5).map { "http://10.0.0.\($0):1" }).places == "10.0.0.1, 10.0.0.2, 10.0.0.3, …")
    #expect(try link(urls: ["http://192.168.1.5@elsewhere.example"]).places == "elsewhere.example")
}

/// The name comes from the link: it stays one short line.
@Test func aPairingLinksNameStaysOneShortLine() throws {
    #expect(try link(name: "Office\n\nMac\u{202E}").shownName == "Office Mac")
    #expect(try link(name: String(repeating: "a", count: 90)).shownName == String(repeating: "a", count: 40) + "…")
    let blank = try link(name: "\u{200B}\n")
    #expect(blank.shownName == blank.computer.id)
}
