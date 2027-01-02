import Testing
@testable import CodyncKit

// Mirrors the desktop's connector-detail.test.ts.

private func option(_ id: String, missing: String? = nil, inputs: [MarketConnector.Input] = []) -> MarketConnector.InstallOption {
    MarketConnector.InstallOption(id: id, kind: "npm", label: id, inputs: inputs, missing: missing)
}

private func item(_ options: [MarketConnector.InstallOption]) -> MarketConnector {
    MarketConnector(name: "io.example/server", title: "Example", options: options)
}

private func installed(auth: String? = nil, registryName: String = "io.example/server", needsReconnect: Bool? = nil) -> InstalledConnector {
    InstalledConnector(id: "c1", name: "Example", description: "", registryName: registryName, kind: "remote", keys: [], auth: auth,
                       needsReconnect: needsReconnect)
}

@Test func theSheetStartsOnAWayToRunThisComputerCanRun() {
    #expect(item([option("oci", missing: "docker"), option("npm")]).firstRunnable == "npm")
    #expect(item([option("oci", missing: "docker")]).firstRunnable == "oci")
    #expect(item([]).firstRunnable == "")
}

@Test func theCardReadsWhatIsInstalledNeverWhatACheckWouldFind() {
    #expect(ConnectorStatus(installed: installed(), option: option("npm")) == .connected)
    #expect(ConnectorStatus(installed: installed(auth: "signedOut"), option: option("npm")) == .needsSignIn)
    #expect(ConnectorStatus(installed: nil, option: option("oci", missing: "docker")) == .needsRuntime("docker"))
    #expect(ConnectorStatus(installed: nil, option: option("npm")) == .notConnected)
    #expect(ConnectorStatus.needsRuntime("docker").event == .needsRuntime)
}

@Test func connectShowsTheSetupFirstOnlyWhenThereIsAChoiceOrKeysToFillIn() {
    let key = MarketConnector.Input(name: "KEY", secret: true, required: true)
    #expect(!item([option("npm")]).needsSetup(option("npm")))
    #expect(item([option("npm"), option("remote")]).needsSetup(option("npm")))
    #expect(item([option("npm", inputs: [key])]).needsSetup(option("npm", inputs: [key])))
}

@Test func onlyTheCatalogEntryItWasInstalledFromCountsAsInstalled() {
    #expect(item([]).installed(in: [installed()])?.id == "c1")
    #expect(item([]).installed(in: [installed(registryName: "io.other/server")]) == nil)
}

@Test func afterAFailedConnectAConnectorItSavedIsNotCalledConnected() {
    #expect(ConnectorStatus(installed: installed(), option: option("npm"), failed: true) == .notConnected)
    #expect(ConnectorStatus(installed: installed(auth: "signedOut"), option: option("npm"), failed: true) == .needsSignIn)
}

@Test func aConnectTapSetsUpInstallsOrFinishesTheSavedConnector() {
    let keyed = option("npm", inputs: [MarketConnector.Input(name: "KEY", secret: true, required: true)])
    #expect(item([keyed]).connectAction(installed: nil, option: keyed, settingUp: false, reinstall: false) == .setUp)
    #expect(item([keyed]).connectAction(installed: nil, option: keyed, settingUp: true, reinstall: false) == .install(keyed))
    #expect(item([option("npm")]).connectAction(installed: nil, option: option("npm"), settingUp: false, reinstall: false) == .install(option("npm")))
    #expect(item([keyed]).connectAction(installed: installed(), option: keyed, settingUp: false, reinstall: false) == .settle(installed()))
    // A failed try that installed it installs again, so typed keys replace the saved ones.
    #expect(item([keyed]).connectAction(installed: installed(), option: keyed, settingUp: true, reinstall: true) == .install(keyed))
    // One installed before the sheet opened only settles again after a failed try, whatever way the sheet shows.
    #expect(item([keyed, option("remote")]).connectAction(installed: installed(), option: keyed, settingUp: true, reinstall: false) == .settle(installed()))
    #expect(item([]).connectAction(installed: nil, option: nil, settingUp: false, reinstall: false) == nil)
    #expect(ConnectAction.setUp.step == .setup)
    #expect(ConnectAction.settle(installed(auth: "signedOut")).step == .signIn)
    #expect(ConnectAction.settle(installed()).step == .install)
}

@Test func connectSignsInAgainOnceTheServerRefusedTheSignInTheConnectorHolds() {
    #expect(ConnectAction.settle(installed(auth: "signedIn", needsReconnect: true)).step == .signIn)
    #expect(ConnectAction.settle(installed(auth: "signedIn", needsReconnect: false)).step == .install)
    // A refused key has no sign-in page, and an older host says nothing of a refusal.
    #expect(ConnectAction.settle(installed(auth: "none", needsReconnect: true)).step == .install)
    #expect(ConnectAction.settle(installed(auth: "signedIn")).step == .install)
}

@Test func connectWaitsForRequiredKeysExceptToRetryASavedConnector() {
    let keyed = option("npm", inputs: [MarketConnector.Input(name: "KEY", secret: true, required: true),
                                       MarketConnector.Input(name: "URL", secret: false, required: true, default: "x")])
    #expect(!keyed.complete([:]))
    #expect(keyed.complete(["KEY": "k"]))
    #expect(ConnectorStatus.notConnected.blocksConnect(option: keyed, values: [:], settingUp: true, installed: nil))
    #expect(!ConnectorStatus.notConnected.blocksConnect(option: keyed, values: [:], settingUp: false, installed: nil))
    #expect(!ConnectorStatus.notConnected.blocksConnect(option: keyed, values: [:], settingUp: true, installed: installed()))
    #expect(ConnectorStatus.notConnected.blocksConnect(option: keyed, values: ["KEY": "", "URL": "y"], settingUp: true, installed: installed()))
    #expect(ConnectorStatus.needsRuntime("docker").blocksConnect(option: keyed, values: ["KEY": "k"], settingUp: true, installed: nil))
    #expect(ConnectorStatus.notConnected.blocksConnect(option: nil, values: [:], settingUp: true, installed: nil))
}
