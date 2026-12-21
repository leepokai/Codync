import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { test } from 'node:test'
import { chatWindowMinHeight, chatWindowMinWidth, frameMinimum, pageBelowFloor } from './chat-layout.ts'

test('the chat window fits a 1080 × 1920 portrait display scaled to 720 points wide (#359)', () => {
  assert.ok(chatWindowMinWidth <= 720)
})

test('the Tailwind window floor matches the native minimum at four pixels per step', async () => {
  const view = await readFile(new URL('../renderer/views/ChatWindow.tsx', import.meta.url), 'utf8')
  assert.ok(view.includes(`chat-window tw:h-full tw:min-w-${chatWindowMinWidth / 4} tw:min-h-${chatWindowMinHeight / 4}`))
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
