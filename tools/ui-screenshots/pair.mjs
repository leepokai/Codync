// One picture of a changed screen for a pull request: before and after beside each other, cut to what changed.
import { sameSize } from './compare.mjs'
import { PNG } from './png.mjs'

/** The clear strip between the two, and the least room around what changed. */
const GAP = 24
const ROOM = 48

/** The stretch of a side to show: what changed with room around it, half of the side at least so one still sees where it is, the whole side when that is most of it. */
function stretch(at, size, side) {
  const length = Math.max(size + 2 * ROOM, Math.ceil(side / 2))
  if (length > side * 0.8) return [0, side]
  return [Math.min(Math.max(0, Math.round(at + size / 2 - length / 2)), side - length), length]
}

/** `before` and `after` side by side around `box`. */
export function pair(before, after, box) {
  const sides = sameSize(before, after)
  const [[x, w], [y, h]] = [stretch(box.x, box.width, sides[0].width), stretch(box.y, box.height, sides[0].height)]
  const both = new PNG({ width: w * 2 + GAP, height: h })
  sides.forEach((png, i) => PNG.bitblt(png, both, x, y, w, h, i * (w + GAP), 0))
  return both
}
