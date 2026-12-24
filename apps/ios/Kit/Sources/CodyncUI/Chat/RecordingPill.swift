import CodyncKit
import SwiftUI

/// Dictation in progress, in place of the composer's mic: stop, the time since it started, and
/// dots that follow the microphone's level (the desktop composer's pill); before that, a cancel and how far the
/// language's speech model is, the first time; a spinner once a recording waits for its transcript.
struct RecordingPill: View {
    let dictation: Dictation
    let height: CGFloat
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: Space.s6) {
            switch dictation.phase {
            case .downloading(let download):
                button("xmark", "Cancel") { dictation.cancelDownload() }
                Spinner(size: 14)
                words(download.percent)
                    .accessibilityLabel(download.label)
            case .transcribing:
                Spinner(size: 14)
                    .frame(width: height - 8, height: height - 8)
                words(L10n.tr("Transcribing…"))
            case .listening, .idle:
                button("stop.fill", "Stop dictating") { dictation.finish() }
                Text(timerInterval: dictation.startedAt...Date.distantFuture, countsDown: false)
                    .font(.subheadline.monospacedDigit())
                    .foregroundStyle(Palette.text)
                LevelDots(level: dictation.level, speaking: false, working: false, reduceMotion: reduceMotion)
                    .frame(width: 32, height: 12)
                    .accessibilityLabel(L10n.tr("Listening"))
            }
        }
        .padding(.leading, Space.s4)
        .padding(.trailing, Space.s10)
        .frame(height: height)
        .background(Palette.bubbleAgent, in: Capsule())
    }

    private func button(_ symbol: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 11, weight: .bold))
                .foregroundStyle(Palette.text)
                .frame(width: height - 8, height: height - 8)
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.tr(label))
        .help(L10n.tr(label))
    }

    private func words(_ text: String) -> some View {
        Text(text)
            .font(.subheadline.monospacedDigit())
            .foregroundStyle(Palette.secondary)
            .lineLimit(1)
    }
}
