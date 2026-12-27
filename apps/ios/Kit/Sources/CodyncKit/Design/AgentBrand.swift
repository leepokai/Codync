import SwiftUI

/// Agents' official brand colors by ACP registry id (docs/design/visual-language.md#agent-logos). The registry's
/// logos are one-color marks, painted with these; `color` is the brand's main color, `gradient` its multi-color mark
/// (`color` is then the gradient's middle, for places that take one color). An agent missing here has a black mark,
/// drawn in ink: black, white in dark mode. Kept in step with the desktop's `agent-brands.ts` and Android's
/// `AGENT_BRANDS` (`tools/repo-lint.mjs` checks the three tables agree).
public struct AgentBrand: Sendable {
    let color: UInt32
    var gradient: [UInt32] = []
    var start: UnitPoint = .bottomLeading
    var end: UnitPoint = .topTrailing

    private static let all: [String: AgentBrand] = [
        "claude-acp": AgentBrand(color: 0xD97757),
        "gemini": AgentBrand(color: 0x9178C7, gradient: [0x4796E3, 0x9178C7, 0xC96673]),
        "antigravity-acp": AgentBrand(color: 0x4285F5),
        "mistral-vibe": AgentBrand(color: 0xFA520F, gradient: [0xFFD800, 0xFFAF00, 0xFF8205, 0xFA500F, 0xE10500], start: .top, end: .bottom),
        "qwen-code": AgentBrand(color: 0x615CED),
        "amp-acp": AgentBrand(color: 0xF34E3F),
        "kiro": AgentBrand(color: 0x9046FF),
        "dsh": AgentBrand(color: 0x4D6BFE),
        "cortex-code": AgentBrand(color: 0x29B5E8),
        "omp": AgentBrand(color: 0x9B4DFF, gradient: [0xED4ABF, 0x9B4DFF, 0x5AD8E6], start: .topLeading, end: .bottomTrailing),
        "minimax-code": AgentBrand(color: 0xF23F5D, gradient: [0xE2167E, 0xFE603C], start: .leading, end: .trailing),
        "junie": AgentBrand(color: 0x47E054),
        "codebuddy-code": AgentBrand(color: 0x6C4DFF, gradient: [0x2EA99D, 0x6C4DFF], start: .bottomTrailing, end: .topLeading),
        "poolside": AgentBrand(color: 0x4137FF),
    ]

    /// The agent's one brand color (a gradient's middle), or nil for a black mark.
    public static func color(registry: String?) -> Color? {
        registry.flatMap { all[$0] }.map { Color(hex: $0.color) }
    }

    /// The paint for this agent's logo: its brand color or gradient, ink for a black-and-white mark.
    public static func style(registry: String?) -> AnyShapeStyle {
        guard let brand = registry.flatMap({ all[$0] }) else { return AnyShapeStyle(Palette.text) }
        if brand.gradient.isEmpty { return AnyShapeStyle(Color(hex: brand.color)) }
        return AnyShapeStyle(LinearGradient(colors: brand.gradient.map { Color(hex: $0) }, startPoint: brand.start, endPoint: brand.end))
    }
}

public extension UsageProvider {
    /// Gauges add Codex's blue, so two providers' bars tell apart.
    var widgetTint: Color { id == "codex" ? Color(light: 0x326FAD, dark: 0x70ACDC) : tint }
}
