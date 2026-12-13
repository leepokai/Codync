import assert from 'node:assert/strict'
import { describe, it } from 'node:test'
import {
  DOCK_WIDTH,
  dockAvailableWidth,
  isBalanceWindow,
  isDockCollapsed,
  isDockNarrow,
  startDockRefresh,
} from './usage/usage-dock-model.ts'

describe('UsageDock layout and collapse rules', () => {
  it('honors the saved collapse preference when the window has room', () => {
    assert.equal(isDockNarrow(1280, 266), false)
    assert.equal(isDockCollapsed(false, false, false), false)
    assert.equal(isDockCollapsed(true, false, false), true)
  })

  it('auto-collapses below 1024px and when a wide sidebar leaves less than the dock width', () => {
    assert.equal(isDockNarrow(1023, 266), true)
    // 1024px window with 420px sidebar leaves 1024 - 64 - 8 - 420 - 420 = 112px < 264px
    assert.equal(dockAvailableWidth(1024, 420), 112)
    assert.equal(isDockNarrow(1024, 420), true)
    assert.equal(isDockCollapsed(false, true, false), true)

    // 1024px with a 266px sidebar leaves 266px >= 264px, so the dock fits without clipping
    assert.equal(dockAvailableWidth(1024, 266), 266)
    assert.equal(dockAvailableWidth(1024, 266) >= DOCK_WIDTH, true)
    assert.equal(isDockNarrow(1024, 266), false)
  })

  it('allows manual override while narrow', () => {
    assert.equal(isDockCollapsed(false, true, true), false)
    assert.equal(isDockCollapsed(true, true, true), false)
  })

  it('distinguishes balance/text windows from percentage windows', () => {
    assert.equal(isBalanceWindow({ text: '$4.20 left' }), true)
    assert.equal(isBalanceWindow({ text: 'Unlimited' }), true)
    assert.equal(isBalanceWindow({ text: '   ' }), false)
    assert.equal(isBalanceWindow({}), false)
  })

  it('refreshes immediately, repeats on the interval, and stops on cleanup', async () => {
    let calls = 0
    const stop = startDockRefresh(() => { calls += 1 }, 20)
    assert.equal(calls, 1)
    await new Promise((r) => setTimeout(r, 55))
    assert.ok(calls >= 2, `expected at least 2 refresh calls, got ${calls}`)
    stop()
    const afterStop = calls
    await new Promise((r) => setTimeout(r, 55))
    assert.equal(calls, afterStop)
  })
})
