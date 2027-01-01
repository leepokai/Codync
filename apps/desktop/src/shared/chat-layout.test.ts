import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { test } from 'node:test'
import { chatWindowMinHeight, chatWindowMinWidth, frameMinimum, pageBelowFloor, railCrowded, railEntryGap, railEntryHeight, railOverflows } from './chat-layout.ts'

test('the chat window fits a 1080 × 1920 portrait display scaled to 720 points wide (#359)', () => {
  assert.ok(chatWindowMinWidth <= 720)
})

test('chat-window.css repeats the window minimum, so keep the two equal', async () => {
  const css = await readFile(new URL('../renderer/views/chat-window.css', import.meta.url), 'utf8')
  assert.match(css, new RegExp(`min-width:\\s*${chatWindowMinWidth}px`))
  assert.match(css, new RegExp(`min-height:\\s*${chatWindowMinHeight}px`))
})

test('nav-rail.css repeats the height of an entry and the gap under it, so keep them equal', async () => {
  const css = await readFile(new URL('../renderer/views/nav-rail.css', import.meta.url), 'utf8')
  const rule = (selector: string) => css.match(new RegExp(`(?:^|\\n)${selector} \\{([^}]*)\\}`))?.[1] ?? ''
  assert.match(rule('\\.nav-rail-entry'), new RegExp(`\\bheight: ${railEntryHeight}px;`))
  assert.match(rule('\\.nav-rail-pages,\\n\\.nav-rail-foot'), new RegExp(`\\bgap: var\\(--space-${railEntryGap}\\);`))
})

test('the rail holds as many entries as fit with the gaps between them, and none more', () => {
  assert.equal(railOverflows(3, 128), false)
  assert.equal(railOverflows(3, 127), true)
  assert.equal(railOverflows(2, 127), false)
  assert.equal(railOverflows(8, Infinity), false)
})

test('the rail is crowded once less than one more entry would fit above its foot', () => {
  assert.equal(railCrowded(3, 172), false)
  assert.equal(railCrowded(3, 171), true)
  assert.equal(railCrowded(8, Infinity), false)
})

test('the window minimum adds the frame and menu bar around the page to its floor (#1268)', () => {
  // The chrome #1268 saw on windows-latest: 16 points wide, 65 tall.
  assert.deepEqual(frameMinimum([1100, 760], [1084, 695]), [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
})

test('a frameless window (macOS hides the title bar) keeps the page floor as its minimum', () => {
  assert.deepEqual(frameMinimum([1100, 760], [1100, 760]), [chatWindowMinWidth, chatWindowMinHeight])
})

test('frameMinimum never drops below the page floor and rounds fractional chrome up', () => {
  assert.deepEqual(frameMinimum([1000, 700], [1020, 720]), [chatWindowMinWidth, chatWindowMinHeight])
  assert.deepEqual(frameMinimum([1100, 760], [1084.4, 695.2]), [chatWindowMinWidth + 16, chatWindowMinHeight + 65])
})

test('a page shorter or narrower than its floor is below it, the floor itself is not', () => {
  assert.equal(pageBelowFloor([chatWindowMinWidth, chatWindowMinHeight]), false)
  assert.equal(pageBelowFloor([chatWindowMinWidth - 16, chatWindowMinHeight]), true)
  assert.equal(pageBelowFloor([chatWindowMinWidth, chatWindowMinHeight - 65]), true)
})
