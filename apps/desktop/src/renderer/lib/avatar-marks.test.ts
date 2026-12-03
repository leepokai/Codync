import assert from 'node:assert/strict'
import { test } from 'node:test'
import { crownSize, needsYouDisc, pauseMarkSize, pauseMarkTop, pauseRenderedSize, PAUSE_RING_PX, statusBadgeBottom, statusDiscBottom, STATUS_RING_PX, unreadDisc } from './avatar-marks.ts'

/** The roster icon sizes the Appearance slider can reach: 24 to 44, step 2. */
const SIZES = Array.from({ length: 11 }, (_, i) => 24 + i * 2)

test('the crown follows the icon size, so a big icon gets a big crown', () => {
  // Ryan: "I like the crown maybe dump it up in size also" — and it must scale with the slider
  // (before, it was floored at 12px and barely grew).
  assert.equal(crownSize(24), 12)
  assert.equal(crownSize(30), 12.6)
  assert.equal(crownSize(44), 18.48)
  // Never shrinks as the icon grows …
  for (let i = 1; i < SIZES.length; i++)
    assert.ok(crownSize(SIZES[i]!) >= crownSize(SIZES[i - 1]!), `crown never shrinks from ${SIZES[i - 1]} to ${SIZES[i]}`)
  // … and above the 12px floor it really follows the slider, step by step.
  for (let i = 1; i < SIZES.length; i++) {
    if (crownSize(SIZES[i - 1]!) <= 12) continue
    assert.ok(crownSize(SIZES[i]!) > crownSize(SIZES[i - 1]!), `crown grows from ${SIZES[i - 1]} to ${SIZES[i]}`)
  }
})

test('the crown is never smaller than it used to be, at any icon size', () => {
  // The old floor was Math.max(12, size * 0.34). The new one is never less.
  for (const size of SIZES) {
    const before = Math.max(12, size * 0.34)
    assert.ok(crownSize(size) >= before, `crown at ${size} is at least the old ${before}`)
  }
})

test('the pause mark is sized by the icon alone, never by the crown', () => {
  // The defect: a lead bot that was also paused lost its mark at the smallest icon, because the
  // mark was shrunk into the gap the crown left. Size no longer depends on the crown at all.
  for (const size of SIZES) {
    assert.equal(pauseMarkSize(size), Math.max(9, size * 0.3))
    assert.ok(pauseMarkSize(size) >= 9, `the mark stays readable at ${size}`)
    assert.ok(pauseMarkSize(size) >= 8, `the mark is never skipped at ${size}`)
  }
})

test('the pause mark scales with the icon too, so the smallest icon still reads', () => {
  assert.equal(pauseMarkSize(24), 9)
  assert.equal(pauseMarkSize(44), 13.2)
  for (let i = 1; i < SIZES.length; i++)
    assert.ok(pauseMarkSize(SIZES[i]!) >= pauseMarkSize(SIZES[i - 1]!), `mark grows from ${SIZES[i - 1]} to ${SIZES[i]}`)
})

test('a lead bot that is paused keeps its mark, at every icon size', () => {
  // Ryan could not test the both-lead-and-paused case. It is the one that used to fail.
  for (const size of SIZES) {
    const mark = pauseMarkSize(size)
    assert.ok(mark >= 8, `a lead+paused bot at ${size} still wears a mark (${mark})`)
    // And it is nudged clear of the crown rather than shrunk to fit.
    assert.ok(pauseMarkTop(size, true) > 0, `the mark at ${size} moves clear of the crown`)
  }
})

test('a bot that is not lead needs no nudging', () => {
  for (const size of SIZES) assert.equal(pauseMarkTop(size, false), 0)
})

test('the nudge clears the part of the crown that hangs below the frame edge', () => {
  // The crown's box is translate(-50%, -44%) with a square box, so about 56% of its width hangs
  // below the frame's top edge. The mark's top has to start at or past that, or the crown covers it.
  for (const size of SIZES) {
    const overhang = crownSize(size) * 0.56
    assert.ok(pauseMarkTop(size, true) >= overhang, `mark at ${size} starts below the crown's overhang`)
  }
})

test('the nudge plus the mark never pushes the mark out of the frame', () => {
  // The mark is pinned top-right; it must still sit inside the icon at the smallest size.
  for (const size of SIZES) {
    const bottom = pauseMarkTop(size, true) + pauseMarkSize(size)
    assert.ok(bottom <= size, `crown ${crownSize(size)} + mark ${pauseMarkSize(size)} fits in ${size}`)
  }
})

/** A box in avatar coordinates. */
function overlapArea(a: { x: number; y: number; w: number; h: number }, b: { x: number; y: number; w: number; h: number }) {
  const w = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)
  const h = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y)
  return w > 0 && h > 0 ? w * h : 0
}

/** The pause mark plus its 1px ring, at the Lucide rendered size. */
function pausePaintedRect(size: number, lead: boolean) {
  const rendered = pauseRenderedSize(size)
  return {
    x: size - rendered - PAUSE_RING_PX,
    y: pauseMarkTop(size, lead) - PAUSE_RING_PX,
    w: rendered + 2 * PAUSE_RING_PX,
    h: rendered + 2 * PAUSE_RING_PX,
  }
}

/** A bottom-right status disc plus its 2px ring. `bottomPx` is the CSS `bottom` (negative hangs below the frame). */
function statusPaintedRect(size: number, disc: number, bottomPx: number) {
  return {
    x: size - disc - STATUS_RING_PX,
    y: size - disc - bottomPx - STATUS_RING_PX,
    w: disc + 2 * STATUS_RING_PX,
    h: disc + 2 * STATUS_RING_PX,
  }
}

test('the pause mark is drawn at the Lucide fallback size, not the requested size', () => {
  // 9 × 1.2 and 13.2 × 1.2. Compared with a tolerance because 0.3 and 1.2 are not binary fractions.
  assert.ok(Math.abs(pauseRenderedSize(24) - 10.8) < 1e-9, `24px rendered ${pauseRenderedSize(24)}`)
  assert.ok(Math.abs(pauseRenderedSize(44) - 15.84) < 1e-9, `44px rendered ${pauseRenderedSize(44)}`)
  assert.ok(pauseRenderedSize(24) > pauseMarkSize(24))
  assert.ok(pauseRenderedSize(44) > pauseMarkSize(44))
})

test('a paused lead does not cover needs-you or unread at 24px or 44px', () => {
  for (const size of [24, 44]) {
    for (const [name, discOf] of [['needs-you', needsYouDisc], ['unread', unreadDisc]] as const) {
      const disc = discOf(size)
      const area = overlapArea(pausePaintedRect(size, true), statusPaintedRect(size, disc, statusDiscBottom(size, disc, true)))
      assert.equal(area, 0, `${name} at ${size}px overlaps the pause mark`)
    }
  }
})

test('the same discs pinned to the corner do cover the pause mark', () => {
  // The defect, locked to the old bottom:0 layout. Unread at 44 already clears, so it is not here.
  const pinned = [
    [24, 'needs-you', needsYouDisc],
    [24, 'unread', unreadDisc],
    [44, 'needs-you', needsYouDisc],
  ] as const
  for (const [size, name, discOf] of pinned) {
    const area = overlapArea(pausePaintedRect(size, true), statusPaintedRect(size, discOf(size), 0))
    assert.ok(area > 0, `${name} at ${size}px should overlap while pinned to the corner`)
  }
})

test('the status disc stays in the corner unless the pause mark would cover it', () => {
  assert.equal(statusDiscBottom(24, needsYouDisc(24), false), 0)
  assert.equal(statusDiscBottom(44, needsYouDisc(44), false), 0)
  assert.equal(statusDiscBottom(44, unreadDisc(44), true), 0)
  // A lead who is not paused draws no pause mark, so the disc does not hang.
  assert.equal(statusBadgeBottom(44, needsYouDisc(44), true, false), 0)
  assert.equal(statusBadgeBottom(24, unreadDisc(24), true, false), 0)
  assert.ok(statusBadgeBottom(24, unreadDisc(24), true, true) < 0)
  assert.ok(statusBadgeBottom(44, needsYouDisc(44), true, true) < 0)
})

test('every roster size keeps the painted pause mark off both status discs', () => {
  for (const size of SIZES) {
    for (const lead of [true, false]) {
      for (const [name, discOf] of [['needs-you', needsYouDisc], ['unread', unreadDisc]] as const) {
        const disc = discOf(size)
        const bottom = statusDiscBottom(size, disc, lead)
        const status = statusPaintedRect(size, disc, bottom)
        assert.equal(status.x + STATUS_RING_PX + disc, size, `${name} at ${size}px left its right edge`)
        assert.ok(bottom <= 0, `${name} at ${size}px moved up`)
        assert.equal(overlapArea(pausePaintedRect(size, lead), status), 0, `${name} at ${size}px lead=${lead}`)
      }
    }
  }
})
