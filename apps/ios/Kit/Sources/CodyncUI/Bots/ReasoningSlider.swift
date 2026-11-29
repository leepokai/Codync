import CodyncKit
import SwiftUI

/// The model's effort, with stops from the harness rather than a fixed list: its name and the level it runs at (the
/// chosen one, else the agent's own, else the middle one) over the system's stepped slider, which ticks and taps at each
/// level. Landing on the agent's own level removes the override, so the bot keeps following the agent.
struct ReasoningSlider: View {
    let option: AgentModels.Option
    @Binding var selection: String?

    private var levels: [AgentModels.Option.Value] { option.values }
    private var shown: Int { option.restingLevel(selection) }
    private var levelName: String { levels.indices.contains(shown) ? L10n.tr(levels[shown].name) : "" }

    var body: some View {
        VStack(spacing: 4) {
            SettingLine(option.name) { Text(levelName).font(.subheadline).foregroundStyle(Palette.text) }
            if levels.count > 1 {
                Slider(value: Binding(get: { Double(shown) }, set: { pick(Int($0.rounded())) }), in: 0...Double(levels.count - 1), step: 1) {
                    Text(L10n.tr(option.name))
                } tick: { SliderTick($0) }
                .tint(Palette.text)
                .accessibilityValue(levelName)
                .accessibilityIdentifier("effort-slider")
            }
        }
    }

    private func pick(_ index: Int) {
        guard levels.indices.contains(index) else { return }
        // Against what is saved, not what shows: the middle level shown by default can be saved, and the agent's own
        // level clears a saved one the model no longer lists.
        let next = option.selection(at: index)
        if next != selection { selection = next }
    }
}
