import assert from 'node:assert/strict'
import { test } from 'node:test'
import { sidebarMinWidth } from '../../shared/chat-layout.ts'
import { fitSidebar, sidebarMax } from './sidebar-width.ts'

test('the list shows the width chosen when the window has room for it', () => {
  assert.equal(fitSidebar(320, 1200), 320)
  assert.equal(sidebarMax(2000), 420)
})

test('a narrow window shows the list narrower, never under its least', () => {
  assert.equal(fitSidebar(320, 720), 228)
  assert.equal(fitSidebar(320, 500), sidebarMinWidth)
})
