import type { CompactionSizes } from '@shared/models'

/** A size as the apps show it: thousands of tokens, `120K`. */
export const sizeLabel = (tokens: number) => `${Math.round(tokens / 1000)}K`

/** A typed size as one the window takes: to the nearest step, within `min` and `max`. */
export function fitSize(sizes: CompactionSizes, tokens: number): number {
  const step = Math.max(sizes.step, 1)
  return Math.min(Math.max(Math.floor((tokens + step / 2) / step) * step, sizes.min), sizes.max)
}

/** What the user typed, in thousands of tokens (`350`, `350K`), as tokens; null when it isn't a size. */
export function parseTypedSize(text: string): number | null {
  const k = Number(text.trim().replace(/k$/i, ''))
  return text.trim() && Number.isFinite(k) && k > 0 ? Math.round(k * 1000) : null
}
