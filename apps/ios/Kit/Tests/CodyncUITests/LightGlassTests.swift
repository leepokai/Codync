import CodyncKit
import Testing
@testable import CodyncUI

@Test func glassTurnsLightInLowPowerModeAndOnAnIPhoneLowOnMemory() {
    let gigabyte: UInt64 = 1 << 30
    #expect(LightGlass.reason(lowPower: false, memory: 8 * gigabyte) == nil)
    #expect(LightGlass.reason(lowPower: true, memory: 8 * gigabyte) == .batterySaver)
    #expect(LightGlass.reason(lowPower: false, memory: 3 * gigabyte) == .lowMemory)
    // What a 4 GB iPhone names is a little under it.
    #expect(LightGlass.reason(lowPower: false, memory: 3_900_000_000) == nil)
}
