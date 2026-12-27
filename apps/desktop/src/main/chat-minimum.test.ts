import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../shared/analytics.ts'
import { chatWindowMinHeight, chatWindowMinWidth } from '../shared/chat-layout.ts'
import { holdPageMinimum, type PageMinimumWindow } from './chat-minimum.ts'

type EventName = 'ready-to-show' | 'show' | 'resize'

const flushMicrotasks = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve()
}

function fakeWindow(initial: { size: [number, number]; chrome: [number, number] }) {
  const listeners = new Map<EventName, Array<() => void>>()
  let size: [number, number] = [...initial.size]
  let min: [number, number] = [chatWindowMinWidth, chatWindowMinHeight]
  let chrome: [number, number] = [...initial.chrome]
  let minimized = false
  let fullScreen = false
  let destroyed = false
  let customPage: (() => [number, number] | Promise<[number, number]>) | null = null
  let emitResizeOnSetSize = false

  const trigger = (event: EventName) => {
    for (const listener of listeners.get(event) ?? []) listener()
  }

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
      if (emitResizeOnSetSize) trigger('resize')
    },
    webContents: {
      executeJavaScript: async () =>
        customPage ? await customPage() : [size[0] - chrome[0], size[1] - chrome[1]],
    },
    on(event: EventName, listener: () => void) {
      const list = listeners.get(event) ?? []
      list.push(listener)
      listeners.set(event, list)
      return win
    },
  }

  const emit = async (event: EventName) => {
    trigger(event)
    await flushMicrotasks()
  }

  return {
    win,
    trigger,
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
    set emitResizeOnSetSize(v: boolean) {
      emitResizeOnSetSize = v
    },
    set customPage(fn: (() => [number, number] | Promise<[number, number]>) | null) {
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

test('a re-entrant resize with the stale page size does not inflate the minimum', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))
  await f.emit('ready-to-show')

  // Simulate Chromium's async visual-properties lag: setSize triggers resize while the page still reports 688 x 490.
  f.size = [...f.min]
  f.emitResizeOnSetSize = true
  f.customPage = () => [chatWindowMinWidth, chatWindowMinHeight - 10]
  await f.emit('resize')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 75])
  assert.deepEqual(f.size, [chatWindowMinWidth + 16, chatWindowMinHeight + 75])
  assert.deepEqual(events, [{ event: 'chat_window_page_short' }])
})

test('a later shortfall on another frame is repaired even when the page matches the stale sample', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))
  await f.emit('ready-to-show')

  f.size = [...f.min]
  f.emitResizeOnSetSize = true
  f.customPage = () => [chatWindowMinWidth, chatWindowMinHeight - 10]
  await f.emit('resize')
  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 75])

  // The page settles without another resize; later the frame grows taller at its minimum width while the chrome grows
  // more, leaving the very page size that was sampled before the repair.
  f.emitResizeOnSetSize = false
  f.customPage = null
  f.size = [chatWindowMinWidth + 16, chatWindowMinHeight + 80]
  f.chrome = [16, 90]
  await f.emit('resize')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 90])
  assert.deepEqual(f.size, [chatWindowMinWidth + 16, chatWindowMinHeight + 90])
})

test('a window forced below an already-correct minimum does not send a false shortfall event', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [0, 27] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))
  await f.emit('ready-to-show')
  assert.deepEqual(f.min, [chatWindowMinWidth, chatWindowMinHeight + 27])

  // Tiling WM shrinks the window below its minimum while chrome is unchanged (still 0 x 27).
  f.size = [600, 500]
  await f.emit('resize')

  assert.deepEqual(f.min, [chatWindowMinWidth, chatWindowMinHeight + 27])
  assert.deepEqual(events, [])
})

test('a resize during executeJavaScript discards the stale sample and retries on the settled size', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))

  let reads = 0
  let resolveFirst!: (size: [number, number]) => void
  f.customPage = () => {
    reads += 1
    if (reads === 1) return new Promise<[number, number]>((resolve) => (resolveFirst = resolve))
    return [f.size[0] - 16, f.size[1] - 65]
  }

  f.trigger('ready-to-show')
  // Frame changes while the first page read is still in flight; the stale read reports the old page.
  f.size = [1200, 820]
  resolveFirst([1084, 695])
  await flushMicrotasks()

  assert.equal(reads, 2)
  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(events, [])
})

test('exhausting all three mid-resize attempts leaves minimum and telemetry untouched', async () => {
  const f = fakeWindow({ size: [1100, 760], chrome: [16, 65] })
  const events: AnalyticsEvent[] = []
  holdPageMinimum(f.win, (e) => events.push(e))

  let reads = 0
  f.customPage = async () => {
    reads += 1
    // Mutate frame size on every read so before !== after for all three attempts.
    f.size = [f.size[0] + 10, f.size[1] + 10]
    return [chatWindowMinWidth - 20, chatWindowMinHeight - 20]
  }

  f.size = [chatWindowMinWidth, chatWindowMinHeight]
  await f.emit('resize')

  assert.equal(reads, 3)
  assert.deepEqual(f.min, [chatWindowMinWidth, chatWindowMinHeight])
  assert.deepEqual(events, [])
})

test('minimized, fullscreen and zero-sized states do not corrupt the minimum or fire false events', async () => {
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

  // A 0x0 page while not minimized (e.g. renderer not laid out) is also ignored by validSize.
  f.minimized = false
  f.size = [...f.min]
  await f.emit('resize')
  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(events, [])

  // Fullscreen has no title/menu bar; showing there must not erase the saved chrome offset.
  f.customPage = null
  f.fullScreen = true
  f.size = [1920, 1080]
  f.chrome = [0, 0]
  await f.emit('show')

  assert.deepEqual(f.min, [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
  assert.deepEqual(events, [])
})
