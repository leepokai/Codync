import assert from 'node:assert/strict'
import { test } from 'node:test'
import { avdName, deleteAvd } from './android-emulator.mjs'

test('a worktree emulator is codync-<sandbox name>', () => assert.equal(avdName('fix-x'), 'codync-fix-x'))

test('deleting refuses an AVD that is not a worktree emulator', async () => {
  for (const avd of ['codync_api36', 'codync_worktree', 'Pixel_7']) await assert.rejects(() => deleteAvd(avd), /isn't a worktree emulator/)
})
