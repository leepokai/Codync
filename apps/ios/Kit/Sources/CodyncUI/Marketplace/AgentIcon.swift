import CodyncKit
import SwiftUI
import UIKit

/// A coding agent's logo, by ACP registry id or by Codync's id for agents outside the registry, in the agent's
/// official colors (`AgentBrand`); a terminal glyph otherwise.
public struct AgentIcon: View {
    let registry: String?
    let size: CGFloat

    public init(registry: String?, size: CGFloat = 20) {
        self.registry = registry
        self.size = size
    }

    public var body: some View {
        Group {
            if let name = registry.map({ "agent-\($0)" }), Self.exists(name) {
                Image(name, bundle: .module).resizable().scaledToFit()
            } else {
                Image(systemName: "terminal").resizable().scaledToFit().padding(size * 0.1)
            }
        }
        .frame(width: size, height: size)
        .foregroundStyle(AgentBrand.style(registry: registry))
    }

    static func hasLogo(_ registry: String) -> Bool { exists("agent-" + registry) }

    private static func exists(_ name: String) -> Bool {
        UIImage(named: name, in: .module, with: nil) != nil
    }
}
