import Observation

/// One of the store's dictionaries as views read it, a key at a time. `@Observable` tells whoever read a dictionary of every
/// change in it, so an open chat was drawn again each time any other bot moved; who reads `self[key]` hears of that key
/// alone, and only when what `value` makes of it is another.
@MainActor final class ObservedByKey<Source: Equatable, Value: Equatable> {
    @MainActor @Observable final class Box {
        @ObservationIgnored var source: Source?
        var value: Value

        init(_ source: Source?, _ value: Value) {
            self.source = source
            self.value = value
        }
    }

    /// One for each key a view has read.
    private var boxes: [String: Box] = [:]
    private let value: (Source?) -> Value

    init(_ value: @escaping (Source?) -> Value) { self.value = value }

    func read(_ key: String, in all: [String: Source]) -> Value {
        if let box = boxes[key] { return box.value }
        let box = Box(all[key], value(all[key]))
        boxes[key] = box
        return box.value
    }

    /// The dictionary is `all` now.
    func changed(to all: [String: Source]) {
        for (key, box) in boxes where box.source != all[key] {
            box.source = all[key]
            let new = value(all[key])
            if box.value != new { box.value = new }
        }
    }
}
