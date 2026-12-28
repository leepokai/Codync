@testable import CodyncKit
import Foundation
import Testing

@Test(arguments: [("pdf", SharedFile.Preview.pdf), ("text", .text), ("video", nil), (nil, nil)] as [(String?, SharedFile.Preview?)])
func sharedFileReadsThePreviewTheComputerStamps(wire: String?, preview: SharedFile.Preview?) throws {
    var file: [String: Any] = ["id": "f", "name": "a", "size": 1, "sha256": "0"]
    file["preview"] = wire
    let decoded = try JSONDecoder().decode(SharedFile.self, from: JSONSerialization.data(withJSONObject: file))
    #expect(decoded.preview == preview)
}

@Test func previewEventSaysKindOutcomeAndStep() {
    #expect(AnalyticsEvent.filePreviewOpened(.pdf, nil).properties == ["kind": .string("pdf"), "outcome": .string("opened")])
    #expect(AnalyticsEvent.filePreviewOpened(.text, .load).properties
        == ["kind": .string("text"), "outcome": .string("failed"), "error": .string("load")])
}
