import assert from 'node:assert/strict'
import { test } from 'node:test'
import { setMaxListeners } from 'node:events'

test('A stored preference of another kind reads as the fallback', async () => {
  const stored = new Map<string, string>([
    ['hiddenComputers', 'null'],
    ['computerOrder', '{"a":1}'],
    ['listHidden', '"yes"'],
    ['desktopSidebarWidth', '300'],
    ['computerAccessSetup', '"ready"'],
  ])
  const events = new EventTarget()
  setMaxListeners(0, events)
  Object.defineProperty(globalThis, 'window', { configurable: true, value: events })
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => void stored.set(key, value) },
  })
  const { prefs } = await import('./prefs.ts')
  assert.equal(prefs.hiddenComputers.get(), '')
  assert.deepEqual(prefs.computerOrder.get(), [])
  assert.equal(prefs.listHidden.get(), false)
  assert.equal(prefs.sidebarWidth.get(), 300)
  assert.equal(prefs.computerAccessSetup.get(), 'ready')
})

test("Threads' old Sort by status on starts the list grouped by status, once; off or never set leaves the grouping", async () => {
  const { moveThreadsByStatus } = await import('./prefs.ts')
  const storage = (entries: [string, string][]) => {
    const map = new Map(entries)
    return { map, getItem: (key: string) => map.get(key) ?? null, setItem: (key: string, value: string) => void map.set(key, value), removeItem: (key: string) => void map.delete(key) }
  }
  const on = storage([['threadsByStatus', 'true'], ['threadsGroup', '"bot"']])
  moveThreadsByStatus(on)
  assert.deepEqual([...on.map], [['threadsGroup', '"status"']])
  for (const entries of [[['threadsByStatus', 'false'], ['threadsGroup', '"bot"']], [['threadsGroup', '"bot"']]] as [string, string][][]) {
    const off = storage(entries)
    moveThreadsByStatus(off)
    assert.deepEqual([...off.map], [['threadsGroup', '"bot"']])
  }
})

test('Conversation text is 12 px by default, and every text size scales the app and Markdown headings and code alike', async () => {
  const set = new Map<string, string>()
  Object.defineProperty(globalThis, 'document', {
    configurable: true,
    value: { documentElement: { style: { setProperty: (name: string, value: string) => void set.set(name, value) } } },
  })
  const { applyTextSize, prefs, TEXT_SIZES } = await import('./prefs.ts')
  // The type ramp and the Markdown sizes in the CSS are drawn for this size.
  applyTextSize(prefs.textSize.get())
  assert.deepEqual([set.get('--conversation'), set.get('--chat'), set.get('--scale')], ['12px', '12px', '1'])
  for (const size of TEXT_SIZES) {
    applyTextSize(size)
    assert.equal(set.get('--chat'), `${size}px`)
    assert.equal(Number(set.get('--scale')), size / 12)
    assert.equal(set.get('--chat-scale'), set.get('--scale'))
  }
})
