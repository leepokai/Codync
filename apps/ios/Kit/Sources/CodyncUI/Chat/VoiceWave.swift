import CodyncKit
import SwiftUI

/// Your voice as it is recorded, over all the width there is: bars as tall as it is loud come in beside the newest sound
/// and move away from it, a quiet moment is a dot, and both ends fade out. Until there is sound for all of it, dots.
/// With Reduce Motion nothing moves: a still row of dots brightens with the voice.
struct VoiceWave: View {
    let level: Float
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var track = VoiceTrack()

    /// How wide a bar is, and a dot across.
    private static let bar: CGFloat = 3
    /// From one bar to the next.
    private static let step: CGFloat = 5
    /// How much of each end fades.
    private static let fade: CGFloat = 24

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.2 : nil)) { context in
            Canvas { canvas, size in
                let moved = reduceMotion ? 0 : track.advance(to: context.date, level: level)
                for i in 0...Int(size.width / Self.step) + 1 {
                    let amount = reduceMotion ? 0 : track.loudness(i)
                    let x = size.width + Self.bar - (CGFloat(i) + moved) * Self.step
                    let height = Self.bar + amount * (size.height - Self.bar)
                    let bar = CGRect(x: x - Self.bar / 2, y: (size.height - height) / 2, width: Self.bar, height: height)
                    let ink = 0.3 + 0.6 * (reduceMotion ? VoiceTrack.loudness(of: level) : min(1, amount * 4))
                    let end = min(1, max(0, min(x, size.width - x) / Self.fade))
                    canvas.fill(Path(roundedRect: bar, cornerRadius: Self.bar / 2), with: .color(Palette.text.opacity(ink * end)))
                }
            }
        }
        // The newest sound is beside the stop button, on whichever side that is.
        .flipsForRightToLeftLayoutDirection(true)
        .accessibilityHidden(true)
    }
}

/// The loudness of the last few seconds, one value a bar.
@MainActor final class VoiceTrack {
    /// How long one bar stands for.
    static let slot: TimeInterval = 0.1
    /// More bars than any message box is wide.
    private static let kept = 400

    /// Oldest first.
    private var bars: [CGFloat] = []
    /// The loudest moment of the bar being recorded, and when it started.
    private var peak: CGFloat = 0
    private var start: Date?

    /// Takes in `level` at `now`; how far the bars have moved toward the next one's place, 0…1.
    func advance(to now: Date, level: Float) -> CGFloat {
        // Off screen for a moment, or the clock was set: it goes on from now.
        if start.map({ !(0...1).contains(now.timeIntervalSince($0)) }) ?? true { start = now }
        peak = max(peak, Self.loudness(of: level))
        while let begun = start, now.timeIntervalSince(begun) >= Self.slot {
            bars.append(peak)
            peak = Self.loudness(of: level)
            start = begun + Self.slot
        }
        if bars.count > Self.kept * 2 { bars.removeFirst(bars.count - Self.kept) }
        return start.map { now.timeIntervalSince($0) / Self.slot } ?? 0
    }

    /// The `i`th newest bar's loudness, 0…1; 0 from before the recording.
    func loudness(_ i: Int) -> CGFloat {
        i < bars.count ? bars[bars.count - 1 - i] : 0
    }

    /// How tall the microphone's `level` stands: a quiet room is a dot, a clear voice nearly the whole height.
    static func loudness(of level: Float) -> CGFloat {
        CGFloat(pow(min(1, max(0, (level - 0.2) / 0.6)), 1.5))
    }
}
