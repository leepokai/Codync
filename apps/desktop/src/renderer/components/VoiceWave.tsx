import { useEffect, useRef } from 'react'
import { usePixelRatio, useReduceMotion } from '../lib/theme'
import { loudnessOf, VoiceTrack } from '../lib/voice-track'

/** How wide a bar is, and a dot across; from one bar to the next; how much of each end fades (px). */
const BAR = 3
const STEP = 5
const FADE = 24

/**
 * Your voice as it is recorded, over all the room it is given (the phones' `VoiceWave`): bars as tall as it is loud come in
 * beside the newest sound and move away from it, a quiet moment is a dot, and both ends fade out. Until there is sound for
 * all of it, dots. With reduced motion nothing moves: a still row of dots brightens with the voice. `level` (0…1) is read
 * every frame; the ink is the text's color.
 */
export function VoiceWave({ level, className }: { level: () => number; className: string }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const still = useReduceMotion()
  const scale = usePixelRatio()
  const live = useRef(level)
  live.current = level

  useEffect(() => {
    const el = canvas.current
    const ctx = el?.getContext('2d')
    if (!el || !ctx) return
    const track = new VoiceTrack()
    let frame = 0
    /** With reduced motion, how bright the dots are, eased toward the voice. */
    let glow = 0
    const draw = (now: number) => {
      const { clientWidth: width, clientHeight: height } = el
      const pixels = [Math.round(width * scale), Math.round(height * scale)] as const
      if (el.width !== pixels[0] || el.height !== pixels[1]) [el.width, el.height] = pixels
      const { color, direction } = getComputedStyle(el)
      const moved = still ? 0 : track.advance(now, live.current())
      glow += (loudnessOf(live.current()) - glow) * 0.08
      // The newest sound is beside the stop button, on whichever side that is.
      ctx.setTransform(direction === 'rtl' ? -scale : scale, 0, 0, scale, direction === 'rtl' ? width * scale : 0, 0)
      ctx.clearRect(0, 0, width, height)
      ctx.fillStyle = color
      for (let i = 0; i <= width / STEP + 1; i++) {
        const amount = still ? 0 : track.loudness(i)
        const x = width + BAR - (i + moved) * STEP
        const bar = BAR + amount * (height - BAR)
        const end = Math.min(1, Math.max(0, Math.min(x, width - x) / FADE))
        ctx.globalAlpha = (0.3 + 0.6 * (still ? glow : Math.min(1, amount * 4))) * end
        ctx.beginPath()
        ctx.roundRect(x - BAR / 2, (height - bar) / 2, BAR, bar, BAR / 2)
        ctx.fill()
      }
      frame = requestAnimationFrame(draw)
    }
    frame = requestAnimationFrame(draw)
    return () => cancelAnimationFrame(frame)
  }, [still, scale])

  return <canvas ref={canvas} aria-hidden="true" className={className} />
}
