import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ScreenState } from '../../shared/models'
import { accessPages, accessPageReady, resumedPage } from './access-onboarding.ts'

test('macOS setup combines three permissions and optional GitHub support', () => {
  assert.deepEqual(accessPages('darwin').map((page) => page.id), ['helper', 'capture', 'input', 'star'])
})

test('other desktops only show supported permissions followed by optional support', () => {
  assert.deepEqual(accessPages('linux').map((page) => page.id), ['portal', 'helper', 'star'])
  assert.deepEqual(accessPages('win32').map((page) => page.id), ['control', 'star'])
})

test('a completed permission can continue before the whole computer is ready', () => {
  const screen = { enabled: true, connected: true, capture: true, input: false, computerUse: false } as ScreenState
  assert.equal(accessPageReady('helper', 'input', screen), true)
  assert.equal(accessPageReady('capture', 'input', screen), true)
  assert.equal(accessPageReady('input', 'input', screen), false)
  assert.equal(accessPageReady('portal', 'portal', screen), false)
  assert.equal(accessPageReady('portal', 'enable', { ...screen, enabled: false, computerUse: true }), true, 'X11: bots need nothing more')
  assert.equal(accessPageReady('helper', 'background', screen), false)
  assert.equal(accessPageReady('capture', 'host', screen), false)
  assert.equal(accessPageReady('capture', 'unavailable', screen), false)
  assert.equal(accessPageReady('helper', 'host', null), false)
  assert.equal(accessPageReady('star', 'ready', screen), false)
})

test('reopening mid-setup returns to the saved page, or past it once its permission is granted', () => {
  const pages = accessPages('darwin').map((page) => page.id)
  const screen = { enabled: true, connected: true, platform: 'macos', capture: false, input: false } as ScreenState
  assert.equal(resumedPage(pages, 'capture', 'capture', screen), 'capture')
  assert.equal(resumedPage(pages, 'capture', 'input', { ...screen, capture: true }), 'input')
  assert.equal(resumedPage(pages, 'capture', 'ready', { ...screen, capture: true, input: true }), 'star')
  assert.equal(resumedPage(pages, 'star', 'capture', screen), 'star')
  // Still waiting for the host or the helper: no decision yet.
  assert.equal(resumedPage(pages, 'capture', 'host', null), null)
  assert.equal(resumedPage(pages, 'capture', 'helper', { ...screen, connected: false }), null)
  // A helper that just reconnected reads as connected with nothing granted until its first status.
  assert.equal(resumedPage(pages, 'capture', 'capture', { ...screen, platform: '' }), null)
  // Windows has no helper: its one page is decided by the host alone.
  assert.equal(resumedPage(accessPages('win32').map((page) => page.id), 'control', 'ready', { ...screen, platform: '', computerUse: true }), 'star')
})
