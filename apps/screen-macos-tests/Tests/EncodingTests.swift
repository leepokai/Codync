import Foundation
import Testing
@testable import ScreenLink

/// Parsed the way `HostLink` parses the host's requests.
private func params(_ json: String) throws -> [String: Any] {
    try #require(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
}

@Test func hostParametersAreClampedAndAZeroLongEdgeIsNoCap() throws {
    let none = Encoding([:])
    #expect(none.maxBitrate == 16_000_000 && none.maxFramerate == 60 && none.maxLongEdge == nil)
    let remote = Encoding(try params(#"{"maxBitrateBps":4000000,"maxFramerate":30,"maxLongEdge":1600}"#))
    #expect(remote.maxBitrate == 4_000_000 && remote.maxFramerate == 30 && remote.maxLongEdge == 1600)
    let lan = Encoding(try params(#"{"maxBitrateBps":99000000,"maxFramerate":120,"maxLongEdge":0}"#))
    #expect(lan.maxBitrate == 16_000_000 && lan.maxFramerate == 60 && lan.maxLongEdge == nil)
    #expect(Encoding(try params(#"{"maxBitrateBps":1}"#)).maxBitrate == 100_000)
}
