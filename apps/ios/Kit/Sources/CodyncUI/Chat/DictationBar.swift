import CodyncKit
import SwiftUI

/// A dictation in progress, in the message box's row beside its send: an X that drops it, the voice as it is recorded over
/// all the width between, and stop. The same bar says how far the language's speech model is, the first time, and that a
/// recording waits for its transcript.
struct DictationBar: View {
    let dictation: Dictation
    /// The buttons' size, as the row's others.
    let height: CGFloat
    @Environment(\.locale) private var locale

    var body: some View {
        HStack(spacing: Space.s8) {
            button("xmark", "Discard dictation", size: 13) { dictation.discard() }
            switch dictation.phase {
            case .downloading(let download): waiting(download.label)
            case .transcribing: waiting(L10n.tr("Transcribing…"))
            case .listening, .idle:
                VoiceWave(level: dictation.level)
                    .frame(maxWidth: .infinity)
                    .frame(height: height - Space.s12)
                    .overlay { elapsed }
                    .transition(.opacity)
                button("stop.fill", "Stop dictating", size: 12) { dictation.finish() }
                    .transition(.opacity)
            }
        }
    }

    /// The time it has been listening, for VoiceOver alone.
    private var elapsed: some View {
        TimelineView(.periodic(from: dictation.startedAt, by: 1)) { context in
            let seconds = max(0, Int(context.date.timeIntervalSince(dictation.startedAt)))
            Color.clear
                .accessibilityElement()
                .accessibilityLabel(L10n.tr("Listening"))
                .accessibilityValue(Duration.seconds(seconds).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide).locale(locale)))
                .accessibilityAddTraits(.updatesFrequently)
        }
    }

    /// What it waits for, in the middle.
    private func waiting(_ words: String) -> some View {
        HStack(spacing: Space.s8) {
            Spinner(size: 14)
            Text(words)
                .font(.subheadline.monospacedDigit())
                .foregroundStyle(Palette.secondary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .transition(.opacity)
    }

    private func button(_ symbol: String, _ label: String, size: CGFloat, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size, weight: .bold))
                .foregroundStyle(Palette.text)
                .frame(width: height, height: height)
                .background(Palette.bubbleAgent, in: Circle())
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.tr(label))
        .help(L10n.tr(label))
    }
}
