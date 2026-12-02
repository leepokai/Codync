import Testing
@testable import CodyncKit

// Mirrors the desktop's connector-detail.test.ts.

private func option(_ id: String, missing: String? = nil, inputs: [MarketConnector.Input] = []) -> MarketConnector.InstallOption {
    MarketConnector.InstallOption(id: id, kind: "npm", label: id, inputs: inputs, missing: missing)
}

private func item(_ options: [MarketConnector.InstallOption]) -> MarketConnector {
    MarketConnector(name: "io.example/server", title: "Example", options: options)
}

private func installed(auth: String? = nil, registryName: String = "io.example/server") -> InstalledConnector {
    InstalledConnector(id: "c1", name: "Example", description: "", registryName: registryName, kind: "remote", keys: [], auth: auth)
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
