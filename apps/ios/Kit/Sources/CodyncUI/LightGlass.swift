import CodyncKit
import Foundation
import Observation

/// Whether the app's own glass (`glass(in:)`) is light: a solid surface that doesn't blur what lies behind it. The blur is
/// drawn again for every frame, which costs battery, so glass turns light by itself, with no setting: in Low Power Mode and
/// on an iPhone low on memory (Android's `LightGlassWhenNeeded`). The system's own bars, sheets and menus stay the system's.
@MainActor
@Observable
final class LightGlass {
    static let shared = LightGlass()

    private(set) var reason: LightGlassReason?
    @ObservationIgnored private var told: Set<LightGlassReason> = []

    private init() {
        update()
        // Lives as long as the app, so nothing takes the observer away.
        NotificationCenter.default.addObserver(forName: .NSProcessInfoPowerStateDidChange, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { LightGlass.shared.update() }
        }
    }

    private func update() {
        let info = ProcessInfo.processInfo
        reason = Self.reason(lowPower: info.isLowPowerModeEnabled, memory: info.physicalMemory)
        if let reason, told.insert(reason).inserted { Analytics.shared.capture(.glassLightened(reason)) }
    }

    nonisolated static func reason(lowPower: Bool, memory: UInt64) -> LightGlassReason? {
        // The 3 GB iPhones; the next have 4 GB, of which the system names a little less.
        if memory < 3_500_000_000 { return .lowMemory }
        return lowPower ? .batterySaver : nil
    }
}
