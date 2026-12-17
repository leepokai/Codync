@testable import CodyncKit
import Foundation
import Testing

@Suite struct ThreadToldTests {
    private func entry(_ data: String, kind: String = "user") throws -> Entry {
        try JSONDecoder().decode(Entry.self, from: Data(#"""
        {"id":"e1","botId":"thread-1","seq":1,"turn":1,"kind":"\#(kind)","rev":1,"createdAt":0,"updatedAt":0,"data":\#(data)}
        """#.utf8))
    }

    @Test func aQuoteSaysWhoseWordsItIsAndThatItsTurnWasLoweredOnlyWhenTheHostSaysSo() throws {
        let cursor = #"{"from":"host","level":"ask","held":"ask","fromThread":{"taskId":"t7","title":"Release note","app":{"label":"Cursor"}}}"#
        #expect(try entry(cursor).toldLine == ["From Cursor's thread Release note", "Held to Ask for this turn"])
        #expect(try entry(#"{"held":"auto","mcp":{"label":"Cursor"}}"#).toldLine == ["From Cursor", "Held to Auto for this turn"])
        #expect(try entry(#"{"level":"ask","held":"sometimes","mcp":{"label":"Cursor"}}"#).toldLine == ["From Cursor"])
        #expect(try entry(#"{"from":"host","fromThread":{"taskId":"t7","title":"Release note"}}"#).toldLine == ["From thread Release note"])
        #expect(try entry(#"{"from":"host","relay":true}"#).toldLine == ["From the chat"])
        #expect(try entry(#"{"from":"host","botReply":true}"#).toldLine == ["From another bot"])
        #expect(try entry(#"{"from":"host"}"#).toldLine.isEmpty)
    }

    @Test func aTitleTheHostHidesNeverShows() throws {
        let hidden = #"{"from":"host","fromThread":{"taskId":"t7","title":"Cursor thread t7","titleHidden":true,"app":{"label":"Cursor"}}}"#
        #expect(try entry(hidden).toldLine == ["From Cursor"])
        let local = #"{"from":"host","fromThread":{"taskId":"t7","title":"thread t7","titleHidden":true}}"#
        #expect(try entry(local).toldLine == ["From another thread"])
    }

    @Test func anOutsideAppsMessageIsAQuoteWhereItCameNeverTheUsers() throws {
        let app = try entry(#"{"text":"Fix login","status":"queued","mcp":{"label":"Cursor"}}"#)
        let thread = [app].threadTranscript
        #expect(thread.told == nil)
        #expect(thread.queue(working: true).isEmpty)
        #expect(thread.hidingQueue(working: true) == [app])
        #expect(app.toldLine == ["From Cursor", "Queued"])
        #expect(try !entry(#"{"text":"Fix login","mcp":{"label":"Cursor"}}"#).isRewindable)
    }

    @Test func onlyWhatTheUserTypedWaitsInTheQueueWhereItCanBeEditedRemovedOrSentNow() throws {
        let mine = try entry(#"{"text":"also the tests","status":"queued"}"#)
        let thread = try entry(#"{"text":"renamed","status":"queued","from":"host","fromThread":{"taskId":"t7","title":"Refactor auth"}}"#)
        let app = try entry(#"{"text":"renamed too","status":"queued","mcp":{"label":"Cursor"}}"#)
        let transcript = [thread, app, mine].threadTranscript
        #expect(transcript.queue(working: true) == [mine])
        #expect(transcript.hidingQueue(working: true) == [thread, app])
    }

    @Test(arguments: ["relay", "botReply"])
    func anAnswerToAThreadTheUserStartedStaysWhereItCame(_ from: String) throws {
        let answer = try entry(#"{"text":"Use returnTo.","from":"host","\#(from)":true}"#)
        #expect([answer].threadTranscript == ThreadTranscript(told: nil, rest: [answer]))
    }

    @Test func aThreadsQuestionNamesItsAppALoweredAnswerAndWorkStillGoing() throws {
        func ask(_ more: String) throws -> ThreadAsk {
            try #require(try entry(#"{"threadAsk":{"taskId":"t1","title":"Fix login"\#(more)}}"#, kind: "notice").data.threadAsk)
        }
        #expect(try ask(#","app":{"label":"Cursor"},"held":"ask","status":"working""#).details == ["Cursor", "Answer held to Ask", "Working"])
        #expect(try ask(#","status":"done""#).details.isEmpty)
        #expect(try ask(#","status":"failed""#).failed)
    }
}
