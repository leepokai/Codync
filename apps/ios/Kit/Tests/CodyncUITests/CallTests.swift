import Foundation
import Observation
import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A call's audio, which the test moves along.
@MainActor @Observable private final class ScriptedEngine: VoiceEngine {
    var phase = VoicePhase.starting
    var muted = false
    private(set) var ended = false
    let level: Float = 0
    let provider: VoiceProvider?
    @ObservationIgnored var onActivityChanged: ((Bool) -> Void)?

    init(_ provider: VoiceProvider?) { self.provider = provider }

    func start() async {
        onActivityChanged?(true)
        phase = .listening
    }

    func end() {
        ended = true
        onActivityChanged?(false)
    }

    func interrupt() {}
    func speak(reply: String) {}
    func announce(_ notice: String) {}
}

/// A phone with a computer and its two bots, and what carried its calls.
@MainActor private final class CallingPhone {
    let remote = FakeRemote(.ready(.direct))
    let accounts: AccountStore
    private(set) var engines: [ScriptedEngine] = []
    private let computer = randomComputer("Mac")
    private let suite: String

    init() async {
        let (storage, suite) = context()
        self.suite = suite
        storage.computers = [computer]
        accounts = AccountStore(storage: storage, cloud: nil) { [remote] in BotStore(computer: $0, storage: storage) { _ in remote } }
        #expect(await until { await self.remote.subscribed })
        await remote.emit(#"{"type":"hello","hostId":"h1","rev":2}"#)
        await remote.emit(#"{"type":"bot","rev":1,"bot":{"id":"b1","name":"Ada","rev":1}}"#)
        await remote.emit(#"{"type":"bot","rev":2,"bot":{"id":"b2","name":"Bo","rev":2}}"#)
        #expect(await until { self.has("b2") })
    }

    func close() {
        accounts.retire()
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
    }

    func reference(_ botId: String) -> BotReference { BotReference(accountId: nil, computerId: computer.id, botId: botId) }

    /// Calls a bot over a provider's voice, or the phone's own; what takes over from either is the phone's own.
    func call(_ botId: String, over provider: VoiceProvider? = nil) {
        var next = provider
        accounts.startCall(reference(botId)) { [self] _ in
            defer { next = nil }
            engines.append(ScriptedEngine(next))
            return engines.last!
        }
    }

    func has(_ botId: String) -> Bool { accounts.stores[computer.id]?.bots[botId] != nil }

    func delete(_ botId: String, rev: Int) async {
        await remote.emit(#"{"type":"bot","rev":\#(rev),"bot":{"id":"\#(botId)","deleted":true,"rev":\#(rev)}}"#)
        #expect(await until { !self.has(botId) })
    }

    func forgetComputer() { accounts.forget(computer.id) }
}

/// A page of the tabs, the sheet over it, and how tall the top of each is: a point, and the bar where there is one.
@MainActor @Observable private final class SheetOverPage {
    var opened = false
    var page: CGFloat?
    var sheet: CGFloat?
}

private struct PageWithSheet: View {
    @Bindable var place: SheetOverPage

    var body: some View {
        top { place.page = $0 }
            .codyncSheet(isPresented: $place.opened, stack: .own) {
                // As a bot's details have a thread, and the thread a conversation: on a page pushed in the sheet.
                NavigationStack(path: .constant([1])) {
                    Color.clear.navigationDestination(for: Int.self) { _ in top { place.sheet = $0 } }
                }
            }
    }

    private func top(_ measured: @escaping (CGFloat) -> Void) -> some View {
        VStack(spacing: 0) {
            CallBarSlot()
            Color.clear.frame(height: 1)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { measured($0) }
    }
}

@MainActor struct CallTests {
    @Test func aCallGoesOnWhateverChatIsOpenUntilAnotherBotIsCalled() async throws {
        let phone = await CallingPhone()
        defer { phone.close() }
        phone.accounts.selection = phone.reference("b1")
        phone.call("b1")
        let first = try #require(phone.engines.first)
        #expect(await until { first.phase == .listening })
        phone.accounts.selection = phone.reference("b2")
        phone.accounts.startThread()
        #expect(phone.accounts.call?.bot == phone.reference("b1") && !first.ended)
        phone.call("b1")
        #expect(phone.engines.count == 1, "it is on the phone already")

        phone.call("b2")
        #expect(phone.accounts.call?.bot == phone.reference("b2") && first.ended)
        #expect(await until { await phone.remote.calls.contains("endCall") }, "its computer files the first one")
    }

    @Test func aCallEndsWithItsBotOnly() async throws {
        let phone = await CallingPhone()
        defer { phone.close() }
        phone.call("b1")
        await phone.delete("b2", rev: 3)
        #expect(phone.accounts.call != nil)
        await phone.delete("b1", rev: 4)
        #expect(phone.accounts.call == nil && phone.engines[0].ended)
    }

    @Test func aCallEndsWithItsComputerAndWithItsAccount() async throws {
        let phone = await CallingPhone()
        defer { phone.close() }
        phone.call("b1")
        phone.forgetComputer()
        #expect(phone.accounts.call == nil && phone.engines[0].ended)

        let other = await CallingPhone()
        defer { other.close() }
        other.call("b1")
        other.accounts.retire()
        #expect(other.accounts.call == nil && other.engines[0].ended)
    }

    @Test func aSheetLeavesTheBarToThePageUnderIt() async throws {
        let phone = await CallingPhone()
        defer { phone.close() }
        phone.call("b1")
        let place = SheetOverPage()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        window.rootViewController = UIHostingController(rootView: PageWithSheet(place: place).environment(phone.accounts))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #expect(await until(10) { (place.page ?? 0) > 1 })
        place.opened = true
        #expect(await until(10) { place.sheet != nil })
        #expect(place.sheet == 1)
    }

    @Test func aProvidersVoiceThatFailsHandsOverToThePhonesOwnStillMuted() async throws {
        let phone = await CallingPhone()
        defer { phone.close() }
        phone.call("b1", over: .openAI)
        let call = try #require(phone.accounts.call)
        #expect(await until { phone.engines[0].phase == .listening })
        call.toggleMute()
        phone.engines[0].phase = .failed("No credit left.", .provider)
        #expect(await until { phone.engines.count == 2 })
        #expect(phone.accounts.call === call && call.isMuted && phone.engines[1].provider == nil)
        #expect(call.notice?.contains("No credit left.") == true)
    }
}
