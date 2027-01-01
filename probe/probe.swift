import Foundation
import Observation

enum Phase: Equatable { case idle, listening, failed(String, Bool) }
@MainActor protocol Engine: AnyObject, Observable { var phase: Phase { get }; var muted: Bool { get } }
@MainActor @Observable final class Device: Engine { var phase = Phase.idle; var muted = false }

@MainActor @Observable final class Call {
    private(set) var session: (any Engine)?
    @ObservationIgnored private var following: Task<Void, Never>?

    private final class Seen: Sendable {
        let engine: ObjectIdentifier; let phase: Phase; let muted: Bool
        @MainActor init(_ engine: any Engine) { self.engine = ObjectIdentifier(engine); phase = engine.phase; muted = engine.muted }
    }
    private struct Parts: Equatable {
        let engine: ObjectIdentifier; let phase: Phase; let muted: Bool
        @MainActor init(_ engine: any Engine) { self.engine = ObjectIdentifier(engine); phase = engine.phase; muted = engine.muted }
    }
    private func changed(_ state: Any?) { print(state as Any) }
    private var seen: Seen? { session.map { Seen($0) } }
    private var parts: Parts? { session.map { Parts($0) } }

    func follow() {
#if V0 // what crashed: a class, optional, the closure on the main actor by name
        following = Task { [weak self] in for await state in Observations({ @MainActor [weak self] in self?.seen }) { self?.changed(state) } }
#elseif V1 // the same without the name
        following = Task { [weak self] in for await state in Observations({ [weak self] in self?.seen }) { self?.changed(state) } }
#elseif V2 // a struct, optional, without the name
        following = Task { [weak self] in for await state in Observations({ [weak self] in self?.parts }) { self?.changed(state) } }
#elseif V3 // a bool, by name
        following = Task { [weak self] in for await state in Observations({ @MainActor [weak self] in self?.seen != nil }) { self?.changed(state) } }
#elseif V4 // a bool, without the name
        following = Task { [weak self] in for await state in Observations({ [weak self] in self?.seen != nil }) { self?.changed(state) } }
#elseif V5 // the sequence made before the task, without the name, a struct
        let states = Observations { [weak self] in self?.parts }
        following = Task { [weak self] in for await state in states { self?.changed(state) } }
#elseif V6 // the same, by name
        let states = Observations { @MainActor [weak self] in self?.parts }
        following = Task { [weak self] in for await state in states { self?.changed(state) } }
#elseif V7 // a string, by name
        following = Task { [weak self] in for await state in Observations({ @MainActor [weak self] in "\(String(describing: self?.parts))" }) { self?.changed(state) } }
#elseif V8 // a string, without the name
        following = Task { [weak self] in for await state in Observations({ [weak self] in "\(String(describing: self?.parts))" }) { self?.changed(state) } }
#elseif V9 // until the call is gone, without the name
        following = Task { [weak self] in
            for await state in Observations.untilFinished({ [weak self] in self.map { .next($0.parts) } ?? .finish }) { self?.changed(state) }
        }
#elseif V10 // an optional bool, by name
        following = Task { [weak self] in for await state in Observations({ @MainActor [weak self] in self?.session?.muted }) { self?.changed(state) } }
#elseif V11 // a class that is there, by name
        following = Task { [weak self] in for await state in Observations({ @MainActor [weak self] in self?.seen ?? Seen(Device()) }) { self?.changed(state) } }
#endif
    }
}
