import Foundation
import Testing
@testable import CodyncKit
@testable import CodyncUI

// Updating a computer that's behind this app, from here (BotStore+HostUpdate).

@MainActor @Test func aComputerThatsBehindUpdatesWhenAsked() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(helloJSON(version: "2.2.0", canUpdate: true))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage, appVersion: VersionMismatch.minHost) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { store.mismatch != nil })
    #expect(store.hostUpdateOffer() == .available(last: nil))

    store.requestHostUpdate()
    #expect(store.hostUpdateOffer() == .updating)
    #expect(await until { await fake.calls.contains("installHostUpdate") })
    // It never came back updated: offered again, saying so.
    guard case let .requested(at) = store.hostUpdate else { Issue.record("not requested"); return }
    #expect(store.hostUpdateOffer(now: at + BotStore.hostUpdateWait) == .available(last: .requested(at: at)))

    await fake.fail("installHostUpdate", times: 1)
    store.requestHostUpdate()
    let failed = HostUpdate.failed(HostError.unreachable.localizedDescription)
    #expect(await until { store.hostUpdate == failed })
    #expect(store.hostUpdateOffer() == .available(last: failed))

    // The computer comes back updated: nothing is left of the request.
    await fake.setHello(helloJSON(version: VersionMismatch.minHost, canUpdate: true))
    await fake.set(.connecting)
    await fake.set(.ready(.relay))
    #expect(await until { store.mismatch == nil })
    #expect(store.hostUpdate == nil)
    // A host that can't update on request offers nothing.
    store.hello?.canUpdate = nil
    #expect(store.hostUpdateOffer() == .unavailable)
}

@MainActor @Test func aChatSaysWhichOtherComputersNeedAnUpdateAndOnceThatThisAppDoes() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let hellos = ["Old": helloJSON(version: "2.2.0"), "New": helloJSON(version: "9.1.0", minApp: "9.0.0"),
                  "Newer": helloJSON(version: "9.2.0", minApp: "9.2.0"), "Fine": helloJSON(version: VersionMismatch.minHost)]
    let computers = ["Old", "New", "Newer", "Fine"].map(randomComputer)
    storage.computers = computers
    var remotes: [ComputerID: FakeRemote] = [:]
    for computer in computers {
        let remote = FakeRemote(.ready(.relay))
        await remote.setHello(hellos[computer.name, default: ""])
        remotes[computer.id] = remote
    }
    let accounts = AccountStore(storage: storage, cloud: nil) { [remotes] computer in
        BotStore(computer: computer, storage: storage, appVersion: VersionMismatch.minHost) { _ in remotes[computer.id]! }
    }
    defer { accounts.retire() }
    let told = { (own: String?) in
        accounts.outdated(of: Set(computers.map(\.id)), beside: computers.first { $0.name == own }?.id).map(\.computer.name).sorted()
    }
    #expect(await until { told(nil) == ["New", "Newer", "Old"] }, "no chat says any of it")
    #expect(told("Fine") == ["New", "Newer", "Old"])
    #expect(told("Old") == ["New", "Newer"], "the box's place has its own")
    #expect(told("New") == ["Old"], "the box's place has this app's")
    #expect(accounts.outdated(of: []).isEmpty, "the list leaves them out")
}

// The Codync row on a computer's card in Computer management.

@Test func theCodyncRowOffersANewerReleaseOrSaysItsCurrent() {
    let line = { (latest: String?, offer: HostUpdateOffer) in
        HostVersionLine.make(version: "2.28.0", latest: latest, mismatch: nil, offer: offer, host: "Mac", os: "macos")
    }
    #expect(line("2.28.0", .available(last: nil)) == HostVersionLine(version: "2.28.0", detail: ["Up to date"]))
    #expect(line("2.27.0", .available(last: nil)).detail == ["Up to date"])
    // A computer that doesn't know the latest release makes no claim.
    #expect(line(nil, .available(last: nil)) == HostVersionLine(version: "2.28.0", detail: []))
    #expect(line("2.29.0", .available(last: nil))
        == HostVersionLine(version: "2.28.0", detail: ["Version 2.29.0 is available."], accessory: .button("Update")))
    // Not from here: it says how, on that computer.
    #expect(line("2.29.0", .unavailable)
        == HostVersionLine(version: "2.28.0", detail: ["Version 2.29.0 is available.", "Open Codync on that Mac and choose Check for Updates."]))
    #expect(line("2.29.0", .updating)
        == HostVersionLine(version: "2.28.0", detail: ["Updating Codync on Mac. This takes a few minutes."], accessory: .updating))
}

@Test func anUpdateToAComputerThatKeepsItsBotsWorkingSaysSo() {
    let line = { (keepsWork: Bool) in
        HostVersionLine.make(version: "2.56.0", latest: "2.57.0", mismatch: nil, offer: .available(last: nil), host: "Mac", os: "macos",
                             keepsWork: keepsWork).detail
    }
    #expect(line(true) == ["Version 2.57.0 is available.", "Bots and threads won't be interrupted."])
    #expect(line(false) == ["Version 2.57.0 is available."])
}

@Test func aComputerTooOldOrAnUpdateThatDidntTakeIsAProblem() {
    let behind = VersionMismatch.updateHost(version: "2.20.0", minimum: "2.26.0")
    let old = HostVersionLine.make(version: "2.20.0", latest: nil, mismatch: behind, offer: .available(last: nil), host: "Mac", os: "linux")
    #expect(old == HostVersionLine(version: "2.20.0", detail: ["Mac needs Codync 2.26.0 or newer."], warns: true, accessory: .button("Update")))
    let manual = HostVersionLine.make(version: "2.20.0", latest: "2.29.0", mismatch: behind, offer: .unavailable, host: "Mac", os: "linux")
    #expect(manual.detail == ["Mac needs Codync 2.26.0 or newer.", "Run codync-host update there."] && manual.warns)
    // A Codync Cloud computer has no terminal: the cloud updates it.
    let cloud = HostVersionLine.make(version: "2.20.0", latest: "2.29.0", mismatch: behind, offer: .unavailable, host: "Cloud",
                                     os: "linux", cloud: true)
    #expect(cloud.detail == ["Cloud needs Codync 2.26.0 or newer.", "Codync Cloud updates it before it next sleeps."])
    let failed = HostVersionLine.make(version: "2.28.0", latest: "2.29.0", mismatch: nil,
                                      offer: .available(last: .failed("A bot is working on this computer.")), host: "Mac", os: "macos")
    #expect(failed == HostVersionLine(version: "2.28.0", detail: ["A bot is working on this computer."], warns: true,
                                      accessory: .button("Try again")))
    // Asked, but the computer never came back updated.
    let stalled = HostVersionLine.make(version: "2.28.0", latest: "2.29.0", mismatch: nil,
                                       offer: .available(last: .requested(at: .now)), host: "Mac", os: "macos")
    #expect(stalled == HostVersionLine(version: "2.28.0", detail: ["Mac didn't finish updating. Try again, or update Codync on that computer."],
                                       warns: true, accessory: .button("Try again")))
}

@MainActor @Test func theCodyncRowComparesWithTheLatestReleaseTheComputerFound() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(helloJSON(version: "2.58.1", canUpdate: true, latestVersion: "2.60.0"))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage, appVersion: VersionMismatch.minHost) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { store.hello != nil })
    #expect(store.hostVersionLine()
        == HostVersionLine(version: "2.58.1", detail: ["Version 2.60.0 is available."], accessory: .button("Update")))
    // Asked, the row shows it under way until the wait is over, then offers it again.
    store.requestHostUpdate()
    #expect(store.hostVersionLine()?.accessory == .updating)
    let ends = try #require(store.hostUpdateWaitEnds)
    #expect(store.hostVersionLine(now: ends)?.accessory == .button("Try again"))
}

@Test func updateNoticesNameTheSideThatNeedsUpdating() {
    let app = UpdateNeededText.detail(.updateApp(minimum: "2.46.3"), host: "Mac", os: nil)
    #expect(app == "This app needs to be 2.46.3 or newer (Mac requires it).")
    let mismatch = VersionMismatch.updateHost(version: "2.20.0", minimum: "2.26.0")
    let host = UpdateNeededText.detail(mismatch, host: "Mac", os: nil, instructions: false)
    #expect(host == "Codync on Mac is 2.20.0; that computer needs Codync 2.26.0 or newer.")
    // A computer that refused the handshake without naming its version.
    let unnamed = UpdateNeededText.detail(.updateHost(version: nil, minimum: "2.58.1"), host: "Mac", os: nil, instructions: false)
    #expect(unnamed == "Mac needs Codync 2.58.1 or newer.")
    let cloud = UpdateNeededText.detail(mismatch, host: "Cloud", os: nil, cloud: true)
    #expect(cloud == "Your cloud computer is updating to Codync 2.26.0 or newer; this app reconnects when it is done.")
    let translated = UpdateNeededText.detail(mismatch, host: "Mac", os: "linux", translate: {
        L10n.tr($0, preference: .zhHant)
    })
    #expect(translated == "Mac 上的 Codync 是 2.20.0；需要把那台電腦上的 Codync 升級到 2.26.0 或更高版本。 請在那台電腦上執行 codync-host update。")
}

@Test func aStalledUpdateSpeaksTheAppLanguage() {
    // The filled sentence goes through the catalog's "{name} didn't finish updating…" template at display time.
    let stalled = UpdateNeededText.notUpdated(.requested(at: .now), host: "Mac")
    #expect(L10n.tr(stalled, preference: .zh) == "Mac 没有完成更新。请再试一次，或在那台电脑上更新 Codync。")
}

@Test func updateCardActionsSpeakTheAppLanguage() {
    // Translated through `L10n.tr` before the cards get them: a `Button` built from a plain `String` shows it verbatim.
    #expect(L10n.tr("Update now", preference: .zhHant) == "立即更新")
    #expect(L10n.tr("Update Codync", preference: .zhHant) == "更新 Codync")
    #expect(L10n.tr("Update", preference: .zhHant) == "更新")
}

/// A cloud computer the cloud never moves to the host this app needs stops reading as updating after the wait (#802).
@MainActor @Test func aCloudUpdateThatNeverLandsStopsReadingAsUpdating() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(helloJSON(version: "2.2.0"))
    let store = BotStore(computer: randomComputer("Cloud"), storage: storage, appVersion: VersionMismatch.minHost) { _ in fake }
    defer { store.retire() }
    store.cloudHosting = CloudHosting(provider: "boat", providerName: "Boat", region: "EU", state: .running)
    store.setActive(true)
    #expect(await until { store.isCloudUpdating })
    #expect(store.connectionLabel == "Updating…")
    #expect(store.cloudUpdateWaitRuns)

    var stalled: [Bool] = []
    let watch = Task { @MainActor in
        await BotStore.stallAfter(.milliseconds(50), Observations { store.cloudUpdateWaitRuns }) { stalled.append($0) }
    }
    defer { watch.cancel() }
    #expect(await until { stalled == [false, true] })
    store.cloudUpdateStalled = true
    #expect(!store.isCloudUpdating)
    #expect(store.isCloudUpdateStalled)
    #expect(store.connectionLabel == "Needs update")
    #expect(UpdateNeededText.cloudStalled(minimum: "2.26.0")
        == "Your cloud computer hasn't moved to Codync 2.26.0 or newer yet. This app keeps trying; if it stays like this, use Report an issue in Settings.")

    // It came back on the host this app needs: nothing is stalled.
    await fake.setHello(helloJSON(version: VersionMismatch.minHost))
    await fake.set(.connecting)
    await fake.set(.ready(.relay))
    #expect(await until { store.mismatch == nil })
    #expect(await until { stalled.last == false })
    #expect(!store.isCloudUpdateStalled)
}

/// Time in the background or reconnecting never counts towards a stalled cloud update (#802).
@MainActor @Test func aCloudUpdateWaitsOnlyWhileTheLinkHolds() async throws {
    let (storage, suite) = context()
    defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.relay))
    await fake.setHello(helloJSON(version: "2.2.0"))
    let store = BotStore(computer: randomComputer("Cloud"), storage: storage, appVersion: VersionMismatch.minHost) { _ in fake }
    defer { store.retire() }
    store.cloudHosting = CloudHosting(provider: "boat", providerName: "Boat", region: "EU", state: .running)
    store.setActive(true)
    #expect(await until { store.cloudUpdateWaitRuns })
    store.connection = .connecting
    #expect(store.awaitsCloudUpdate && !store.cloudUpdateWaitRuns)
    store.connection = .computerOffline(lastSeen: nil)
    #expect(!store.cloudUpdateWaitRuns)
    store.connection = .online
    store.isActive = false
    #expect(store.awaitsCloudUpdate && !store.cloudUpdateWaitRuns)
}
