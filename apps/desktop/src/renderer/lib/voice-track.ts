/** How long one bar stands for. */
const SLOT_MS = 100
/** More bars than any message box is wide. */
const KEPT = 400

/** How tall the microphone's `level` stands, 0…1: a quiet room is a dot, a clear voice nearly the whole height. */
export const loudnessOf = (level: number) => Math.min(1, Math.max(0, (level - 0.2) / 0.6)) ** 1.5

/** The loudness of the last few seconds, one value a bar (the phones' `VoiceTrack`). */
export class VoiceTrack {
  /** Oldest first. */
  private bars: number[] = []
  /** The loudest moment of the bar being recorded, and when it started. */
  private peak = 0
  private start: number | null = null

  /** Takes in `level` at `now` (ms); how far the bars have moved toward the next one's place, 0…1. */
  advance(now: number, level: number): number {
    // Out of sight for a moment (a hidden window draws nothing): it goes on from now.
    let start = this.start !== null && now >= this.start && now - this.start <= 1000 ? this.start : now
    this.peak = Math.max(this.peak, loudnessOf(level))
    for (; now - start >= SLOT_MS; start += SLOT_MS) {
      this.bars.push(this.peak)
      this.peak = loudnessOf(level)
    }
    if (this.bars.length > KEPT * 2) this.bars = this.bars.slice(-KEPT)
    this.start = start
    return (now - start) / SLOT_MS
  }

  /** The `i`th newest bar's loudness, 0…1; 0 from before the recording. */
  loudness(i: number): number {
    return this.bars[this.bars.length - 1 - i] ?? 0
  }
}
