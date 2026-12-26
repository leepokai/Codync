import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

/// Tool-call labels from the host (`tool`, `input`), the same as the desktop's `tool-labels.ts`.
@Suite struct ToolLabelTests {
    private func decode(_ json: String) throws -> EntryData {
        try JSONDecoder().decode(EntryData.self, from: Data(json.utf8))
    }

    @Test func aLabelAndItsArgumentsDecode() throws {
        let d = try decode(#"{"title":"mcp__chat__add_task","tool":{"server":"chat","name":"add_task","title":"Add task: Fix login","icon":"task"},"input":{"title":"Fix login","n":3,"tags":["a"]}}"#)
        #expect(d.tool?.icon == "task")
        #expect(d.tool?.title == "Add task: Fix login")
        let params = try #require(d.toolParams)
        #expect(params.map(\.name) == ["n", "tags", "title"])
        #expect(params.map(\.value) == ["3", #"["a"]"#, "Fix login"])
    }

    /// An approval card's whole arguments, and none when its command says it all.
    @Test func aCardsWholeArgumentsComeBeforeTheShortenedOnes() throws {
        let whole = try decode(#"{"input":{"body":"cut…"},"arguments":{"body":"all of it"}}"#)
        #expect(whole.toolParams?.map(\.value) == ["all of it"])
        #expect(try decode(#"{"input":{"command":"ls"},"arguments":{}}"#).toolParams == nil)
    }

    @Test func aLabelFromANewerHostStillDecodes() throws {
        let d = try decode(#"{"tool":{"title":"Brand new","icon":"hologram","extra":1},"input":"not an object"}"#)
        #expect(d.tool?.server == "")
        #expect(ToolLabels.mark(d.tool?.icon ?? "") == .symbol("point.3.connected.trianglepath.dotted"))
        #expect(d.toolParams == nil)
    }

    @Test func eachKindUsesTheFeaturesOwnSymbol() {
        #expect(ToolLabels.mark("workflow") == .asset("workflow"))
        #expect(ToolLabels.mark("bot") == .asset("bot"))
        #expect(ToolLabels.mark("network") == .network)
        #expect(ToolLabels.mark("task") == .symbol("checklist"))
        #expect(ToolLabels.mark("computer") == .symbol("cursorarrow.motionlines"))
    }

    @Test func aLabeledRequestReadsAsItsSentence() {
        var d = EntryData()
        d.title = "github-create_pull_request: create_pull_request"
        d.tool = ToolLabel(server: "github", name: "create_pull_request", title: "GitHub · Create pull request", icon: "mcp", site: "github.com")
        let words = Request.words(d)
        #expect(words.name == "GitHub · Create pull request")
        #expect(words.source == nil)
        #expect(!words.literal)
        d.tool = nil
        #expect(Request.words(d).source == "github")
    }
}
