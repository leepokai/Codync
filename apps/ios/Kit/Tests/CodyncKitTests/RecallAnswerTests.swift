import Foundation
import Testing
@testable import CodyncKit

struct RecallAnswerTests {
    private func decode(_ json: String) throws -> RecallAnswer {
        try JSONDecoder().decode(RecallAnswer.self, from: Data(json.utf8))
    }

    @Test func aRecalledMessageBringsItsFilesBackAsAlreadyOnTheComputer() throws {
        let id = UUID()
        let back = try decode(#"{"text":"update the README","attachments":[{"id":"\#(id.uuidString.lowercased())","name":"shot.png","size":12}],"pasted":["x"]}"#)
        #expect(back.refused == nil)
        #expect(back.pasted == ["x"])
        let files = back.files { _ in nil }
        #expect(files.map(\.id) == [id])
        #expect(files.first?.uploaded == true)
        #expect(files.first?.byteCount == 12, "its size, though its bytes stayed on the computer")
        #expect(refill(back.text, keeping: " also this ") == "update the README\n\nalso this")
    }

    @Test func aRefusalLeavesTheBoxAndAnUnknownReasonReadsAsGone() throws {
        #expect(try decode(#"{"refused":"sent"}"#).refused == .sent)
        #expect(try decode(#"{"refused":"sending"}"#).refused == .sending)
        #expect(try decode(#"{"refused":"somethingNew"}"#).refused == .gone)
    }
}
