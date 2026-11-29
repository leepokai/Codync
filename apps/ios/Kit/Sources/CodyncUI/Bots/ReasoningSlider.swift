import CodyncKit
import SwiftUI

/// The model's effort, with stops from the harness rather than a fixed list: its name and a menu of the levels (Default
/// first: no override, the agent's own level) over the system's stepped slider, which ticks and taps at each level.
/// Left at Default, the knob rests on the agent's own level (else the middle one) with the track unfilled.
struct ReasoningSlider: View {
    let option: AgentModels.Option
    @Binding var selection: String?

    private var levels: [AgentModels.Option.Value] { option.values }
    private var chosen: Int? { option.level(selection) }
    private var resting: Int { option.restingLevel(selection) }
    private var defaultName: String {
        L10n.tr("Default") + (option.defaultLevel.map { " · " + L10n.tr(levels[$0].name) } ?? "")
    }

    var body: some View {
        VStack(spacing: 4) {
            SettingLine(option.name) {
                ChoicePicker(selection: Binding(get: { chosen.map { levels[$0].id } }, set: { selection = $0 }),
                             options: [(id: nil, label: defaultName)] + levels.map { (id: Optional($0.id), label: $0.name) })
            }
            if levels.count > 1 {
                Slider(value: Binding(get: { Double(resting) }, set: { pick(Int($0.rounded())) }), in: 0...Double(levels.count - 1), step: 1,
                       neutralValue: chosen == nil ? Double(resting) : nil) {
                    Text(L10n.tr(option.name))
                } tick: { SliderTick($0) }
                .tint(Palette.text)
                .accessibilityValue(chosen.map { L10n.tr(levels[$0].name) } ?? defaultName)
            }
        }
    }

    private func pick(_ index: Int) {
        guard levels.indices.contains(index) else { return }
        selection = levels[index].id
    }
}
