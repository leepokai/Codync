import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../shared/analytics.ts'
import { chatWindowMinHeight, chatWindowMinWidth } from '../shared/chat-layout.ts'
import { holdPageMinimum, type PageMinimumWindow } from './chat-minimum.ts'

type EventName = 'ready-to-show' | 'show' | 'resize'

function fakeWindow(initial: { size: [number, number]; chrome: [number, number] }) {
  const listeners = new Map<EventName, Array<() => void>>()
  let size: [number, number] = [...initial.size]
  let min: [number, number] = [chatWindowMinWidth, chatWindowMinHeight]
  let chrome: [number, number] = [...initial.chrome]
  let minimized = false
  let fullScreen = false
  let destroyed = false
  let customPage: (() => [number, number]) | null = null

  const win: PageMinimumWindow = {
    isDestroyed: () => destroyed,
    isMinimized: () => minimized,
    isFullScreen: () => fullScreen,
    getSize: () => [...size],
    getMinimumSize: () => [...min],
    setMinimumSize: (w, h) => {
      min = [w, h]
    },
    setSize: (w, h) => {
      size = [w, h]
    },
    webContents: {
      executeJavaScript: async () =>
        customPage ? customPage() : [size[0] - chrome[0], size[1] - chrome[1]],
    },
    on(event: EventName, listener: () => void) {
      const list = listeners.get(event) ?? []
      list.push(listener)
      listeners.set(event, list)
      return win
    },
  }

  const emit = async (event: EventName) => {
    for (const listener of listeners.get(event) ?? []) listener()
    // Let the async measure/apply microtasks settle.
    for (let i = 0; i < 6; i++) await Promise.resolve()
  }

  return {
    win,
    emit,
    get size() {
      return size
    },
    set size(next: [number, number]) {
      size = next
    },
    get min() {
      return min
    },
    set chrome(next: [number, number]) {
      chrome = next
    },
    set minimized(v: boolean) {
      minimized = v
    },
    set fullScreen(v: boolean) {
      fullScreen = v
    },
    set destroyed(v: boolean) {
      destroyed = v
    },
    set customPage(fn: (() => [number, number]) | null) {
      customPage = fn
    },
  }
}

test('ready-to-show sets the minimum from the page without needing show (#1268)', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))

  await f.emit('ready-to-show')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(f.size, [1100, 760])
  assert.deepEqual(events, [])
})

test('a window at its minimum whose page falls below the floor re-measures, grows, and tracks once', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))
  await f.emit('ready-to-show')

  // Shrink to the current minimum, then simulate chrome growing (e.g. moving to another display scale).
  f.size = [...f.min]
  f.chrome = [16, 75]
  await f.emit('resize')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 75])
  assert.deepEqual(f.size, [chatWindowMinWidth + 16, chatWindowMinHeight + 75])
  assert.deepEqual(events, [{ event: 'chat_window_page_short' }])

  // A second shortfall still fixes the minimum but does not send a second event in the same run.
  f.chrome = [16, 80]
  await f.emit('resize')
  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 80])
  assert.deepEqual(events, [{ event: 'chat_window_page_short' }])
})

test('minimized or fullscreen states do not corrupt the minimum or fire false events', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))
  await f.emit('ready-to-show')

  // Minimizing on Windows can report a tiny iconic frame and a 0x0 page.
  f.minimized = true
  f.size = [160, 28]
  f.customPage = () => [0, 0]
  await f.emit('resize')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(events, [])

  // Fullscreen has no title/menu bar; showing there must not erase the saved chrome offset.
  f.minimized = false
  f.customPage = null
  f.fullScreen = true
  f.size = [1920, 1080]
  f.chrome = [0, 0]
  await f.emit('show')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(events, [])
})
