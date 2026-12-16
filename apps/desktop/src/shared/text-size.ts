/** The desktop window's text sizes: whole points in a bounded range, 12 pt as the reference size. */
export const MIN_TEXT_SIZE = 11
export const MAX_TEXT_SIZE = 18
export const DEFAULT_TEXT_SIZE = 12
export const TEXT_SIZES = Array.from({ length: MAX_TEXT_SIZE - MIN_TEXT_SIZE + 1 }, (_, index) => MIN_TEXT_SIZE + index)

/** A whole-point size inside the range; unreadable input falls back to the reference size. */
export function clampTextSize(size: number) {
  if (!Number.isFinite(size)) return DEFAULT_TEXT_SIZE
  return Math.min(MAX_TEXT_SIZE, Math.max(MIN_TEXT_SIZE, Math.round(size)))
}

/** The size's label: the reference size says so, the rest are only their point size. */
export function textSizeLabel(size: number, tr: (text: string) => string) {
  return size === DEFAULT_TEXT_SIZE ? tr('{size} pt (Default)').replaceAll('{size}', String(size)) : `${size} pt`
}

/** The next larger (`up`) or smaller whole-point size, staying at either end. */
export function stepTextSize(size: number, up: boolean) {
  return clampTextSize(clampTextSize(size) + (up ? 1 : -1))
}
