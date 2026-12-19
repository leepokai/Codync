import Foundation
import Synchronization
import Testing
@testable import CodyncUI

/// The cache and icon writes leave the main thread (the system killed the app while its main thread was still
/// writing them as it suspended), and land in the order they were asked.
@MainActor @Test func writesRunOffTheMainThreadInOrder() {
    let seen = Mutex<[(Int, Bool)]>([])
    for i in 0..<20 {
        BackgroundWrite.enqueue("Test") { seen.withLock { $0.append((i, Thread.isMainThread)) } }
    }
    BackgroundWrite.flush()
    let writes = seen.withLock { $0 }
    #expect(writes.map(\.0) == Array(0..<20))
    #expect(writes.allSatisfy { !$0.1 })
}
