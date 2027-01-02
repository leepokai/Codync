import AuthenticationServices
import Foundation
import Testing
@testable import CodyncKit

@Test func onlyTheAppSendsSoTestRunsArentCountedAsUsers() {
    // A test run's main bundle is Xcode's runner, whose version (16.0, 27.2) showed up as the app's in PostHog.
    #expect(!Analytics.sendsFrom(Bundle.main.bundleURL))
    #expect(Analytics.sendsFrom(URL(filePath: "/private/var/containers/Bundle/Application/X/Codync.app")))
    #expect(!Analytics.sendsFrom(URL(filePath: "/Applications/Xcode.app/Contents/Developer/usr/bin")))
}

@MainActor
@Test func analyticsIsOnByDefaultAndIdentifiesOnlyTheFirstAccount() throws {
    let defaults = try #require(UserDefaults(suiteName: "AnalyticsTests-\(UUID())"))
    let analytics = Analytics(defaults: defaults) { _ in false }

    // On until turned off; off drops what's queued and records nothing more.
    #expect(analytics.isEnabled)
    analytics.capture(.appOpened())
    #expect(analytics.pending.map(\.event) == ["app_opened"])
    analytics.setEnabled(false)
    analytics.capture(.appOpened())
    #expect(analytics.pending.isEmpty)

    // Signed out: the install ID with its own person profile, the common properties.
    analytics.setEnabled(true)
    analytics.capture(.computerPaired(via: .qr, computer: "AAECAwQFBgcICQoLDA0ODw"))
    let anon = try #require(analytics.pending.first)
    #expect(anon.event == "computer_paired")
    #expect(anon.properties["via"] == .string("qr"))
    #expect(anon.properties["computer"] == .string("2d6878bee20aba04"))
    #expect(anon.properties["$process_person_profile"] == .bool(true))
    #expect(anon.properties["$lib"] == .string("codync-ios"))
    #expect(anon.properties["$os"] == .string("iOS"))
    #expect(anon.properties["$geoip_disable"] == nil)
    #expect(anon.properties["env"] != nil && anon.properties["app_version"] != nil)

    // Signed in: $identify links the install ID once, then events carry the user ID.
    analytics.userID = { "user_1" }
    analytics.capture(.signedIn(.apple))
    analytics.capture(.voiceCallStarted(.onDevice))
    let names = analytics.pending.map(\.event)
    #expect(names == ["computer_paired", "$identify", "signed_in", "voice_call_started"])
    let identify = analytics.pending[1]
    #expect(identify.distinct_id == "user_1")
    #expect(identify.properties["$anon_distinct_id"] == .string(anon.distinct_id))
    #expect(analytics.pending[2].properties["$process_person_profile"] == .bool(true))

    // Another account on this phone: the install ID already joined the first, so no second $identify.
    analytics.userID = { "user_2" }
    analytics.capture(.signedIn(.apple))
    #expect(analytics.pending.last?.distinct_id == "user_2")
    #expect(analytics.pending.filter { $0.event == "$identify" }.count == 1)

    // The computer key matches the host's (host/src/analytics.rs `computer_tag_matches_the_iphone`).
    #expect(Analytics.computerTag("AAECAwQFBgcICQoLDA0ODw") == "2d6878bee20aba04")

    // Turning it off drops what wasn't sent.
    analytics.setEnabled(false)
    #expect(analytics.pending.isEmpty)
}

@Test func eventPropertiesAreTypedAndUseTheCatalogNames() throws {
    func json(_ event: AnalyticsEvent) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return String(decoding: try encoder.encode(event.properties), as: UTF8.self)
    }
    #expect(try json(.pairingLinkAnswered(.cancel)) == #"{"answer":"cancel"}"#)
    // Booleans and counts go out as JSON booleans and numbers, not strings.
    #expect(try json(.appOpened(notifications: .notAsked, widgets: 2)) == #"{"notifications":"not_asked","widgets":2}"#)
    #expect(try json(.appOpened()) == "{}")
    #expect(try json(.notificationsAnswered(granted: false, source: .widgets)) == #"{"granted":false,"source":"widgets"}"#)
    #expect(try json(.settingChanged(.liveActivities, on: true)) == #"{"on":true,"setting":"live_activities"}"#)
    // Multi-word values are snake_case, as in the catalog.
    #expect(try json(.signInFailed(.google, reason: .cancelled)) == #"{"provider":"google","reason":"cancelled"}"#)
    #expect(try json(.addToAccountFailed(.declined)) == #"{"reason":"declined"}"#)
    #expect(try json(.screenViewed(.botDetails)) == #"{"screen":"bot_details"}"#)
    #expect(try json(.imagePreviewAction(.zoom, from: .viewer)) == #"{"action":"zoom","from":"viewer","outcome":"done"}"#)
    #expect(try json(.imagePreviewAction(.copyName, from: .menu)) == #"{"action":"copy_name","from":"menu","outcome":"done"}"#)
    // A failure names a bounded category, never the picture.
    #expect(try json(.imagePreviewAction(.copyImage, from: .menu, outcome: .failed(.convert)))
        == #"{"action":"copy_image","error":"convert","from":"menu","outcome":"failed"}"#)
    #expect(try json(.imagePreviewAction(.download, from: .viewer, outcome: .failed(.transfer)))
        == #"{"action":"download","error":"transfer","from":"viewer","outcome":"failed"}"#)
    #expect(try json(.imagePreviewAction(.copyImage, from: .viewer, outcome: .failed(.unavailable)))
        == #"{"action":"copy_image","error":"unavailable","from":"viewer","outcome":"failed"}"#)
    #expect(try json(.imagePreviewAction(.copyImage, from: .viewer, outcome: .failed(.clipboard)))
        == #"{"action":"copy_image","error":"clipboard","from":"viewer","outcome":"failed"}"#)
    #expect(try json(.composerFilesPasted(.field, files: 1)) == #"{"files":1,"from":"field","outcome":"attached"}"#)
    #expect(try json(.composerFilesPasted(.menu, files: 0, failure: .unreadable))
        == #"{"error":"unreadable","files":0,"from":"menu","outcome":"failed"}"#)
    #expect(try json(.composerFilesPasted(.field, files: 0, failure: .tooLarge))
        == #"{"error":"too_large","files":0,"from":"field","outcome":"failed"}"#)
    #expect(AnalyticsEvent.composerFilesPasted(.field, files: 1).name == "composer_files_pasted")
    #expect(AnalyticsEvent.artifactBoxToggled(open: true, by: .button, draft: false).name == "artifact_box_toggled")
    #expect(try json(.artifactBoxToggled(open: false, by: .sent, draft: false)) == #"{"by":"sent","draft":false,"open":false}"#)
    #expect(AnalyticsEvent.planUnavailable(reason: "agent", at: .menu).name == "plan_unavailable")
    #expect(try json(.planUnavailable(reason: "temp_folder", at: .command)) == #"{"at":"command","reason":"temp_folder"}"#)
    #expect(AnalyticsEvent.draftFilesRestoreFailed(files: 2).name == "draft_files_restore_failed")
    #expect(try json(.draftFilesRestoreFailed(files: 2)) == #"{"files":2}"#)
    #expect(AnalyticsEvent.channelVersionRefused(needs: .host).name == "channel_version_refused")
    // A cloud update that never landed (#802) says only that it stalled.
    #expect(AnalyticsEvent.cloudUpdateStalled.name == "cloud_update_stalled")
    #expect(try json(.cloudUpdateStalled) == "{}")
    #expect(try json(.channelVersionRefused(needs: .init(.updateHost(version: nil, minimum: "2.58.1")))) == #"{"needs":"host"}"#)
    #expect(try json(.channelVersionRefused(needs: .init(.updateApp(minimum: "3.0.0")))) == #"{"needs":"app"}"#)
    #expect(AnalyticsEvent.PairingFailure(HostError.versionRefused(.updateHost(version: nil, minimum: "2.58.1"))) == .outdatedHost)
    #expect(AnalyticsEvent.PairingFailure(HostError.versionRefused(.updateApp(minimum: "3.0.0"))) == .upgradeRequired)
    #expect(try json(.imagePreviewOpened) == "{}")
    #expect(AnalyticsEvent.imagePreviewOpened.name == "image_preview_opened")
    #expect(try json(.detailsPageOutOfView) == "{}")
    #expect(AnalyticsEvent.detailsPageOutOfView.name == "details_page_out_of_view")
    #expect(try json(.chatScrollUndone) == "{}")
    #expect(AnalyticsEvent.chatScrollUndone.name == "chat_scroll_undone")
    #expect(try json(.agentBrowsed(.left)) == #"{"outcome":"left"}"#)
    #expect(AnalyticsEvent.agentBrowsed(.left).name == "agent_browsed")
    #expect(AnalyticsEvent.drawerUsed(.bots, .swipe, .row).name == "drawer_used")
    #expect(try json(.drawerUsed(.bots, .swipe, .row)) == #"{"by":"swipe","ended":"row","list":"bots"}"#)
    #expect(try json(.drawerUsed(.threads, .button, .new)) == #"{"by":"button","ended":"new","list":"threads"}"#)
    #expect(AnalyticsEvent.sidebarShown.name == "sidebar_shown")
    #expect(try json(.sidebarShown) == "{}")
    #expect(AnalyticsEvent.messageBoxModelOpened(.fallback).name == "message_box_model_opened")
    #expect(try json(.messageBoxModelOpened(.action)) == #"{"by":"action"}"#)
    #expect(AnalyticsEvent.messageBoxReturned(writing: true).name == "message_box_returned")
    #expect(try json(.messageBoxReturned(writing: false)) == #"{"writing":false}"#)
    #expect(AnalyticsEvent.tabsSlid(picked: true, lens: .drawn).name == "tabs_slid")
    #expect(try json(.tabsSlid(picked: false, lens: .failed)) == #"{"lens":"failed","picked":false}"#)
    #expect(AnalyticsEvent.newThreadOpened(.tab).name == "new_thread_opened")
    #expect(try json(.newThreadOpened(.tab)) == #"{"by":"tab"}"#)
    #expect(AnalyticsEvent.threadGone(.notification).name == "thread_gone")
    #expect(try json(.threadGone(.notification)) == #"{"from":"notification"}"#)
    // Only what kind of thing the search led to, never the words.
    #expect(AnalyticsEvent.moreSearched(.skill).name == "more_searched")
    #expect(try json(.moreSearched(.skill)) == #"{"outcome":"skill"}"#)
    #expect(try json(.moreSearched(.failed, error: .unreachable)) == #"{"error":"unreachable","outcome":"failed"}"#)
    #expect(try json(.connectorDetailOpened(.search, state: .notConnected)) == #"{"from":"search","state":"not_connected"}"#)
    #expect(AnalyticsEvent.imagePreviewAction(.zoom, from: .viewer).name == "image_preview_action")
    #expect(try json(.connectorDetailOpened(.chat, state: .needsRuntime)) == #"{"from":"chat","state":"needs_runtime"}"#)
    #expect(try json(.connectorConnectTapped(.extensions, step: .signIn)) == #"{"from":"extensions","step":"sign_in"}"#)
    #expect(try json(.connectorConnectFinished(.extensions, outcome: .connected)) == #"{"from":"extensions","outcome":"connected"}"#)
    // `error` only when it failed: which step, never the connector.
    #expect(try json(.connectorConnectFinished(.chat, outcome: .failed(.signIn)))
        == #"{"error":"sign_in","from":"chat","outcome":"failed"}"#)
    #expect(AnalyticsEvent.connectorDetailOpened(.chat, state: .connected).name == "connector_detail_opened")
    #expect(AnalyticsEvent.connectorConnectTapped(.chat, step: .setup).name == "connector_connect_tapped")
    #expect(AnalyticsEvent.connectorConnectFinished(.chat, outcome: .cancelled).name == "connector_connect_finished")
    #expect(try json(.voiceCallStarted(.onDevice)) == #"{"engine":"on_device"}"#)
    #expect(AnalyticsEvent.voiceCallLeftChat.name == "voice_call_left_chat")
    #expect(try json(.voiceCallLeftChat) == "{}")
    #expect(try json(.voiceCallQuality(.gemini, readyMs: 1200, reconnects: 1, stuck: .none, failure: .connection))
        == #"{"engine":"gemini","failure":"connection","ready_ms":1200,"reconnects":1,"stuck":"none"}"#)
    // An engine that was never ready leaves `ready_ms` out.
    #expect(try json(.voiceCallQuality(.onDevice, readyMs: nil, reconnects: 0, stuck: .connecting, failure: .none))
        == #"{"engine":"on_device","failure":"none","reconnects":0,"stuck":"connecting"}"#)
    // Google Search adds whether it was on and how many answers used it, never the query.
    #expect(try json(.voiceCallQuality(.gemini, readyMs: 900, reconnects: 0, stuck: .none, failure: .none, searches: 2))
        == #"{"engine":"gemini","failure":"none","google_search":true,"ready_ms":900,"reconnects":0,"searches":2,"stuck":"none"}"#)
    // On-device speech: `engine` only once a language was heard, `error` only when it failed; never the language or words.
    #expect(try json(.onDeviceSpeech(.call, engine: "speech_transcriber", failure: nil))
        == #"{"engine":"speech_transcriber","outcome":"done","use":"call"}"#)
    #expect(try json(.onDeviceSpeech(.dictation, engine: nil, failure: "offline"))
        == #"{"error":"offline","outcome":"failed","use":"dictation"}"#)
    #expect(try json(.onDeviceSpeech(.call, engine: "speech_transcriber", failure: nil, lastWordsMissing: true))
        == #"{"engine":"speech_transcriber","last_words_missing":true,"outcome":"done","use":"call"}"#)
    #expect(AnalyticsEvent.callPressIgnored(replaced: .stop).name == "call_press_ignored")
    #expect(try json(.callPressIgnored(replaced: .stop)) == #"{"replaced":"stop"}"#)
    #expect(try json(.speechModelDownload(engine: "dictation_transcriber", .installed, seconds: 9))
        == #"{"engine":"dictation_transcriber","outcome":"installed","seconds":9}"#)
    #expect(try json(.speechModelDownload(engine: "speech_transcriber", .failed("download"), seconds: 30))
        == #"{"engine":"speech_transcriber","error":"download","outcome":"failed","seconds":30}"#)
    #expect(AnalyticsEvent.onDeviceSpeech(.call, engine: nil, failure: nil).name == "on_device_speech")
    #expect(AnalyticsEvent.speechModelDownload(engine: "", .cancelled, seconds: 0).name == "speech_model_download")
    #expect(try json(.linkOpened(.installCommand)) == #"{"link":"install_command"}"#)
    #expect(try json(.linkOpened(.installLink)) == #"{"link":"install_link"}"#)
    #expect(try json(.onboardingStepViewed(.choose)) == #"{"step":"choose"}"#)
    #expect(try json(.onboardingStepViewed(.cloud)) == #"{"step":"cloud"}"#)
    #expect(try json(.onboardingCompleted(via: .cloud)) == #"{"via":"cloud"}"#)
    #expect(try json(.signedOutPairingsMoved(computers: 2, keys: .rescan)) == #"{"computers":2,"keys":"rescan"}"#)
    #expect(try json(.cloudKeySaved(.refused, provider: "instabox")) == #"{"outcome":"refused","provider":"instabox"}"#)
    #expect(try json(.cloudOfferOpened(provider: "instabox")) == #"{"provider":"instabox"}"#)
    #expect(try json(.cloudComputerCreated(.created, provider: "boat")) == #"{"outcome":"created","provider":"boat"}"#)
    #expect(AnalyticsEvent.cloudComputerCreated(.failed, provider: "boat").name == "cloud_computer_created")
    // Refused: the cloud said what to fix (at the limit, no key, or the provider turned the key down).
    #expect(AnalyticsEvent.CloudCreateOutcome(CloudError(status: 409, code: "conflict")) == .refused)
    #expect(AnalyticsEvent.CloudCreateOutcome(CloudError(status: 422, code: "keyRefused")) == .refused)
    #expect(AnalyticsEvent.CloudCreateOutcome(CloudError(status: 503, code: "providerUnavailable")) == .failed)
    #expect(AnalyticsEvent.CloudCreateOutcome(URLError(.timedOut)) == .failed)
    #expect(try json(.cloudComputerRenamed(.renamed)) == #"{"outcome":"renamed"}"#)
    #expect(AnalyticsEvent.cloudComputerRenamed(.failed).name == "cloud_computer_renamed")
    #expect(try json(.cloudComputerDeleted(.deleted, provider: "boat")) == #"{"outcome":"deleted","provider":"boat"}"#)
    #expect(AnalyticsEvent.cloudComputerDeleted(.failed, provider: "boat").name == "cloud_computer_deleted")
    #expect(try json(.cloudSnapshotsDeleted(.failed, provider: "instabox")) == #"{"outcome":"failed","provider":"instabox"}"#)
    #expect(AnalyticsEvent.cloudSnapshotsDeleted(.deleted, provider: "boat").name == "cloud_snapshots_deleted")
    #expect(try json(.cloudKeyRemoved(.removed, provider: "boat")) == #"{"outcome":"removed","provider":"boat"}"#)
    #expect(AnalyticsEvent.cloudKeyRemoved(.failed, provider: "boat").name == "cloud_key_removed")
    #expect(AnalyticsEvent.CloudDeleteOutcome(CloudError(status: 409, code: "conflict")) == .refused)
    #expect(AnalyticsEvent.CloudDeleteOutcome(CloudError(status: 503, code: "providerUnavailable")) == .failed)
    #expect(AnalyticsEvent.CloudRemoveOutcome(CloudError(status: 409, code: "conflict")) == .refused)
    #expect(AnalyticsEvent.CloudRemoveOutcome(URLError(.timedOut)) == .failed)
    #expect(AnalyticsEvent.groupPlaced(.made(chosen: true), computers: 2).name == "group_placed")
    #expect(try json(.groupPlaced(.made(chosen: true), computers: 2)) == #"{"chosen":true,"computers":2,"outcome":"made"}"#)
    #expect(try json(.groupPlaced(.blocked(.account), computers: 3)) == #"{"computers":3,"outcome":"blocked","why":"account"}"#)
    #expect(AnalyticsEvent.conversationUnfolded(.talks, count: 2).name == "conversation_unfolded")
    #expect(try json(.conversationUnfolded(.records, count: 3)) == #"{"count":3,"what":"records"}"#)
    #expect(AnalyticsEvent.notificationOpened(.needsInput).name == "notification_opened")
    #expect(AnalyticsEvent.NotificationKind(category: "needsInput") == .needsInput)
    #expect(AnalyticsEvent.NotificationKind(category: "other") == nil)

    // Why pairing failed: a category, never the error's text; called off isn't a failure.
    #expect(AnalyticsEvent.PairingFailure(Pairing.Problem.outdatedHost) == .outdatedHost)
    #expect(AnalyticsEvent.PairingFailure(HostError.http(401, "secret")) == .unauthorized)
    #expect(AnalyticsEvent.PairingFailure(HostError.http(403, "This pairing code expired.")) == .expired)
    #expect(AnalyticsEvent.PairingFailure(HostError.http(403, "The computer didn't let this phone in.")) == .unauthorized)
    #expect(AnalyticsEvent.PairingFailure(HostError.computerOffline(lastSeen: nil)) == .unreachable)
    #expect(AnalyticsEvent.PairingFailure(URLError(.timedOut)) == .timeout)
    #expect(AnalyticsEvent.PairingFailure(CocoaError(.fileNoSuchFile)) == .other)
    #expect(AnalyticsEvent.PairingFailure(CancellationError()) == nil)
    // A network failure other than a timeout is unreachable, as on Android.
    #expect(AnalyticsEvent.PairingFailure(URLError(.notConnectedToInternet)) == .unreachable)
}

@MainActor
@Test func crashReportsSendNamesAndFramesButNoMessage() throws {
    // MetricKit's call-stack JSON: the root frame crashed, each first sub-frame is its caller.
    let loadedAt = ["Codync": 0x1_0480_0000, "SwiftUI": 0x1_8a00_0000, "CodyncKit": 0x1_0600_0000]
    let uuids = ["Codync": "d97c7f78-3fcc-389d-9047-deafc1d7bdc3", "SwiftUI": "11111111-2222-3333-4444-555555555555",
                 "CodyncKit": "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"]
    func frame(_ binary: String, _ offset: Int, _ caller: String = "") -> String {
        let address = (loadedAt[binary] ?? 0) + offset
        return #"{"binaryName":"\#(binary)","offsetIntoBinaryTextSegment":\#(offset),"binaryUUID":"\#(uuids[binary] ?? "")","address":\#(address),"sampleCount":1\#(caller.isEmpty ? "" : #","subFrames":[\#(caller)]"#)}"#
    }
    let crashed = frame("CodyncKit", 3, frame("SwiftUI", 2, frame("Codync", 1)))
    let json = #"{"callStackPerThread":true,"callStacks":[{"threadAttributed":false,"callStackRootFrames":[\#(frame("libsystem_kernel.dylib", 9))]},{"threadAttributed":true,"callStackRootFrames":[\#(crashed)]}]}"#
    let p = CrashReports.properties(callStack: Data(json.utf8), exceptionType: 1, signal: 11, appVersion: "2.14.1")

    #expect(p["$exception_level"] == .string("fatal"))
    #expect(p["process"] == .string("ios"))
    #expect(p["app_version"] == .string("2.14.1"))
    guard case .array(let list) = p["$exception_list"], case .object(let exception) = list.first,
          case .object(let stack) = exception["stacktrace"], case .array(let frames) = stack["frames"] else {
        Issue.record("no exception")
        return
    }
    #expect(exception["type"] == .string("EXC_BAD_ACCESS"))
    #expect(exception["value"] == .string("SIGSEGV"))
    // The attributed thread, oldest first: the crashing frame is last.
    let functions = frames.compactMap { if case .object(let f) = $0 { f["function"] } else { nil } }
    #expect(functions == [.string("Codync + 1"), .string("SwiftUI + 2"), .string("CodyncKit + 3")])
    let inApp = frames.compactMap { if case .object(let f) = $0 { f["in_app"] } else { nil } }
    #expect(inApp == [.bool(true), .bool(false), .bool(true)])
    // PostHog symbolicates an address with the dSYM of the binary loaded at `image_addr`.
    #expect(frames.last == .object(["platform": .string("apple"), "function": .string("CodyncKit + 3"), "module": .string("CodyncKit"),
                                    "in_app": .bool(true), "instruction_addr": .string("0x106000003"), "image_addr": .string("0x106000000")]))
    // The binary's UUID as posthog-cli uploads it: uppercase.
    let image = { (name: String, at: String) in
        Analytics.Value.object(["type": .string("macho"), "debug_id": .string(uuids[name, default: ""].uppercased()), "image_addr": .string(at)])
    }
    #expect(p["$debug_images"] == .array([image("Codync", "0x104800000"), image("SwiftUI", "0x18a000000"), image("CodyncKit", "0x106000000")]))

    // Unknown numbers fall back to generic names; nothing but names and addresses is sent.
    let unknown = CrashReports.properties(callStack: Data("{}".utf8), exceptionType: 99, signal: nil, appVersion: "1")
    let encoded = String(decoding: try JSONEncoder().encode(unknown), as: UTF8.self)
    #expect(encoded.contains(#""type":"Crash""#) && encoded.contains(#""frames":[]"#) && unknown["$debug_images"] == nil)
    // A crash without frames says why, in the payload's key names only.
    #expect(unknown["stack_problem"] == .string("no callStacks"))
    #expect(p["stack_problem"] == nil)
    let broken = CrashReports.stack(Data(#"{"callStacks":[{"callStackRootFrames":[{"subFrames":"secret"}]}]}"#.utf8))
    #expect(broken.frames.isEmpty)
    #expect(broken.problem == "unreadable: callStacks.0.callStackRootFrames.0.subFrames: type mismatch")
    // An attributed thread with no frames falls back to one that has them, and says so.
    let empty = CrashReports.stack(Data(#"{"callStacks":[{"threadAttributed":true,"callStackRootFrames":[]},{"callStackRootFrames":[\#(frame("Codync", 7))]}]}"#.utf8))
    #expect(empty.frames.count == 1)
    #expect(empty.problem == "attributed thread has no frames")
    let none = CrashReports.stack(Data(#"{"callStacks":[{"threadAttributed":true}]}"#.utf8))
    #expect(none.frames.isEmpty && none.problem == "no frames")
    // An address written as a float still counts.
    let float = CrashReports.stack(Data(#"{"callStacks":[{"callStackRootFrames":[{"binaryName":"Codync","address":4370464775.0,"offsetIntoBinaryTextSegment":7.0}]}]}"#.utf8))
    #expect(float.frames == [.object(["platform": .string("apple"), "function": .string("Codync + 7"), "module": .string("Codync"),
                                      "in_app": .bool(true), "instruction_addr": .string("0x104800007"), "image_addr": .string("0x104800000")])])
    #expect(float.problem == nil)

    // A runaway stack keeps the 200 frames nearest the crash, all in one binary.
    var deep = frame("Codync", 0)
    for i in 1...250 { deep = frame("Codync", i, deep) }
    let capped = CrashReports.stack(Data(#"{"callStacks":[{"callStackRootFrames":[\#(deep)]}]}"#.utf8))
    #expect(capped.frames.count == 200 && capped.images.count == 1)
    #expect(capped.frames.last == .object(["platform": .string("apple"), "function": .string("Codync + 250"), "module": .string("Codync"),
                                           "in_app": .bool(true), "instruction_addr": .string("0x1048000fa"), "image_addr": .string("0x104800000")]))

    // Recorded like any other event: off records nothing.
    let defaults = try #require(UserDefaults(suiteName: "CrashReportsTests-\(UUID())"))
    let analytics = Analytics(defaults: defaults) { _ in false }
    analytics.record("$exception", p)
    #expect(analytics.pending.first?.properties["process"] == .string("ios"))
    #expect(analytics.pending.first?.properties["$lib"] == .string("codync-ios"))
    analytics.setEnabled(false)
    analytics.record("$exception", p)
    #expect(analytics.pending.isEmpty)
}

@Test func hangReportsAreAppHangErrorsWithTheirStack() {
    // A hang's stack is the main thread where it stood still (the folder picker's relayout in 2.57.2).
    let json = #"{"callStacks":[{"threadAttributed":true,"callStackRootFrames":[{"binaryName":"Codync","binaryUUID":"d97c7f78-3fcc-389d-9047-deafc1d7bdc3","offsetIntoBinaryTextSegment":5,"address":4370464773}]}]}"#
    let p = CrashReports.hangProperties(callStack: Data(json.utf8), seconds: 7.6, appVersion: "2.57.3")
    guard case .array(let list) = p["$exception_list"], case .object(let exception) = list.first,
          case .object(let stack) = exception["stacktrace"], case .array(let frames) = stack["frames"] else {
        Issue.record("no exception")
        return
    }
    #expect(exception["type"] == .string("AppHang"))
    #expect(exception["value"] == .string(""))
    #expect(frames.count == 1)
    #expect(p["$exception_level"] == .string("error"))
    #expect(p["hang_seconds"] == .int(8))
    #expect(p["app_version"] == .string("2.57.3"))
    #expect(p["process"] == .string("ios"))
}

@MainActor
@Test func eventsShareASessionAndACrashGoesToTheLaunchItEnded() throws {
    let defaults = try #require(UserDefaults(suiteName: "AnalyticsSessionTests-\(UUID())"))
    // The first launch ever has no session to put a crash in.
    let first = Analytics(defaults: defaults) { _ in false }
    first.recordCrash([:])
    first.capture(.appOpened())
    first.capture(.voiceCallStarted(.cloud))
    let sessions = first.pending.map { $0.properties["$session_id"] }
    #expect(sessions[0] == nil && sessions[1] != nil && sessions[1] == sessions[2])

    // The next launch starts its own session; a crash MetricKit reports then belongs to the last one.
    let next = Analytics(defaults: defaults) { _ in false }
    next.recordCrash([:])
    next.capture(.appOpened())
    #expect(next.pending[0].properties["$session_id"] == sessions[1])
    #expect(next.pending[1].properties["$session_id"] != sessions[1])
}

@Test func aSessionEndsAfterHalfAnHourIdleOrADayInAll() {
    var session = AnalyticsSession()
    let t0 = Date(timeIntervalSince1970: 1_800_000_000)
    let first = session.id(at: t0)
    // A UUIDv7 whose first 48 bits are its start in milliseconds.
    let hex = first.replacingOccurrences(of: "-", with: "")
    #expect(hex.prefix(12) == String(format: "%012llx", UInt64(1_800_000_000_000)) && Array(hex)[12] == "7")
    #expect(session.id(at: t0 + 29 * 60) == first)
    let start = t0 + 60 * 60
    let second = session.id(at: start)
    #expect(second != first, "idle for 31 minutes")

    // Busy without a break: a new one once it has run for a day.
    var t = start
    while t <= start + 24 * 3600 {
        #expect(session.id(at: t) == second)
        t += 20 * 60
    }
    #expect(session.id(at: t) != second)
}

@Test func aPairingThatFailedAsOtherSaysWhatItRanIntoAsOnAndroid() throws {
    func json(_ error: any Error) throws -> String? {
        guard let event = AnalyticsEvent.pairingFailure(error) else { return nil }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return String(decoding: try encoder.encode(event.properties), as: UTF8.self)
    }
    #expect(try json(CloudError(status: 0, code: "noDirectAddress")) == #"{"cause":"no_direct_address","reason":"other"}"#)
    #expect(try json(CloudError(status: 0, code: "noCertificate")) == #"{"cause":"no_certificate","reason":"other"}"#)
    #expect(try json(CloudError(status: 0, code: "signInForShortCode")) == #"{"cause":"short_code_needs_account","reason":"other"}"#)
    #expect(try json(CloudError(status: 404, code: "notFound")) == #"{"cause":"cloud","reason":"other"}"#)
    #expect(try json(HostError.http(500, "secret")) == #"{"cause":"host","reason":"other"}"#)
    #expect(try json(CocoaError(.fileNoSuchFile)) == #"{"cause":"other","reason":"other"}"#)
    #expect(try json(URLError(.timedOut)) == #"{"reason":"timeout"}"#)
    #expect(try json(CancellationError()) == nil)
}

@Test func aSignInErrorSaysWhatItRanIntoNeverItsText() throws {
    #expect(AnalyticsEvent.SignInCause(URLError(.notConnectedToInternet)) == .network)
    #expect(AnalyticsEvent.SignInCause(ASAuthorizationError(.failed)) == .provider)
    #expect(AnalyticsEvent.SignInCause(CocoaError(.fileNoSuchFile)) == .other)
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    let event = AnalyticsEvent.signInFailed(.apple, reason: .error, cause: .refused)
    #expect(String(decoding: try encoder.encode(event.properties), as: UTF8.self) == #"{"cause":"refused","provider":"apple","reason":"error"}"#)
}

@Test func onlyAScrollLateMoreThanTheEyeForgivesCountsAsAStutter() throws {
    typealias Stutter = AnalyticsEvent.ScrollStutter
    #expect(Stutter(late: 0.5, of: 0.9) == nil, "too short to say")
    #expect(Stutter(late: 0.01, of: 2) == nil)
    #expect(Stutter(late: 0.04, of: 2) == .over10)
    #expect(Stutter(late: 0.2, of: 2) == .over50)
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    let stuttered = AnalyticsEvent.chatScrollStuttered(.over10, working: true)
    #expect(stuttered.name == "chat_scroll_stuttered")
    #expect(String(decoding: try encoder.encode(stuttered.properties), as: UTF8.self) == #"{"late":"over_10","working":true}"#)
    let lightened = AnalyticsEvent.glassLightened(.batterySaver)
    #expect(lightened.name == "glass_lightened")
    #expect(String(decoding: try encoder.encode(lightened.properties), as: UTF8.self) == #"{"reason":"battery_saver"}"#)
    let moved = AnalyticsEvent.chatPictureMoved(.unknown)
    #expect(moved.name == "chat_picture_moved")
    #expect(String(decoding: try encoder.encode(moved.properties), as: UTF8.self) == #"{"size":"unknown"}"#)
    let stayed = AnalyticsEvent.keyboardStayed(.drag)
    #expect(stayed.name == "keyboard_stayed")
    #expect(String(decoding: try encoder.encode(stayed.properties), as: UTF8.self) == #"{"by":"drag"}"#)
}
