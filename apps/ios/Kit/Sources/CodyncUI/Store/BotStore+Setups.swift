import CodyncKit
import Foundation

/// The computer's installs as Extensions shows them: beside each agent, and as a notice once one ends or asks something.
extension BotStore {
    func applyAgentSetups(_ next: [AgentSetup]) {
        let noticed = next.noticed(since: agentSetups)
        let kept = setupNotices.filter { n in next.contains { $0.term == n.term && $0.state == n.state } && !noticed.contains { $0.term == n.term } }
        Motion.animate {
            setupNotices = kept + noticed
            agentSetups = next
        }
        // An install that ended changed what is on the computer.
        if noticed.contains(where: { $0.state == .done || $0.state == .failed }) {
            Task { await refreshBackends() }
        }
    }

    /// The user saw how install `term` went (opened it, or put the notice away).
    public func dismissSetupNotice(_ term: String) {
        Motion.animate { setupNotices.removeAll { $0.term == term } }
    }

    /// Ends install `term` on the computer: the only way one stops, since closing its sheet leaves it running.
    func stopSetup(_ term: String) async {
        try? await client?.termClose(term)
    }
}
