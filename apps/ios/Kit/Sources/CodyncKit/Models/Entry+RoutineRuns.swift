import Foundation

public extension Entry {
    /// A routine run's status line: its "Routine · <name>" or an automatic "Trying again" after a failure, which Show
    /// routine runs off hides. A failure that waits on the user (`error` style), "Created routine" (no `runId`) and a
    /// workflow's lines (a `runId`, no `routineId`) aren't.
    var isRoutineStatus: Bool { kind == "notice" && data.routineId != nil && data.runId != nil && data.style != "error" }
}

public extension Array where Element == Entry {
    /// The chat without routines' run lines unless `shown` (Settings › Chat › Show routine runs); a run's reply shows
    /// either way.
    func showingRoutineRuns(_ shown: Bool) -> [Entry] {
        shown ? self : filter { !$0.isRoutineStatus }
    }
}
