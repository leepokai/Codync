import Foundation
import Testing
@testable import CodyncKit

/// The same rows and notes as the desktop's `screen-capability.test.ts`, compared by meaning: the tests run in the system language.
struct ScreenCapabilityTests {
    private func screen(_ json: String) throws -> ScreenState {
        try JSONDecoder().decode(ScreenState.self, from: Data(json.utf8))
    }

    @Test func aComputerSaysHowEachOfTheTwoIsAndWhyNot() throws {
        let gnome = try screen("""
        {"enabled":true,"platform":"linux","computerUse":true,"capabilities":[
          {"feature":"computerUse","level":"partial","backend":"portal","reason":"asksAfterRestart"},
          {"feature":"remoteScreen","level":"unsupported","reason":"gstreamerMissing","detail":"gstreamer1.0-nice"}]}
        """)
        let use = try #require(gnome.capabilityRow(.computerUse))
        #expect(use.value == "Partial")
        #expect(use.why == L10n.tr("Asks for approval again after each restart"))
        let remote = try #require(gnome.capabilityRow(.remoteScreen))
        #expect(remote.value == "Not available")
        #expect(remote.why?.contains("gstreamer1.0-nice") == true)
        #expect(gnome.accessGuidance.contains("gstreamer1.0-nice"), "no setup there can fix it")
        #expect(ScreenState().capabilityRow(.computerUse) == nil, "an older host")
    }

    @Test func aReasonThisAppDoesntKnowShowsNoExplanation() throws {
        let later = try screen(#"{"capabilities":[{"feature":"computerUse","level":"unsupported","reason":"later"}]}"#)
        let row = try #require(later.capabilityRow(.computerUse))
        #expect(row.value == "Not available" && row.why == nil)
    }

    @Test func aNewerHostsFeatureOrLevelLeavesTheRestReadable() throws {
        let later = try screen("""
        {"enabled":true,"capabilities":[{"feature":"later","level":"full"},{"feature":"computerUse","level":"later"},{"feature":"remoteScreen","level":"full"}]}
        """)
        #expect(later.enabled)
        #expect(later.capabilityRow(.remoteScreen)?.value == "Ready")
        #expect(later.capabilityRow(.computerUse)?.value == "Not available")
    }

    @Test func useTheComputerReadsWhatBotsCanDoNotTheRemoteScreenSwitch() throws {
        let off = try screen("""
        {"platform":"linux","computerUse":true,"capabilities":[{"feature":"computerUse","level":"full"},{"feature":"remoteScreen","level":"full"}]}
        """)
        #expect(off.capabilityRow(.remoteScreen)?.value == "Off")
        #expect(off.computerUseNote == L10n.tr("Let this bot see the screen and use the mouse and keyboard, even with Remote screen off."))
        let mac = try screen(#"{"platform":"macos","capabilities":[{"feature":"computerUse","level":"unsupported","reason":"remoteScreenOff"}]}"#)
        #expect(mac.computerUseNote == L10n.tr("Turn on Remote screen on that Mac first."))
        #expect(!mac.computerUseImpossible, "it can be turned on ahead of setup")
        let server = try screen(#"{"platform":"linux","capabilities":[{"feature":"computerUse","level":"unsupported","reason":"noDisplay"}]}"#)
        #expect(server.computerUseImpossible)
    }
}
