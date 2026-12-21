import assert from 'node:assert/strict'
import { test } from 'node:test'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { avdName, deleteAvd, stopAvd } from './android-emulator.mjs'

test('a worktree emulator is codync-<sandbox name>', () => assert.equal(avdName('fix-x'), 'codync-fix-x'))

test('deleting refuses an AVD that is not a worktree emulator', async () => {
  for (const avd of ['codync_api36', 'codync_worktree', 'Pixel_7']) await assert.rejects(() => deleteAvd(avd), /isn't a worktree emulator/)
})

test('deleting refuses a name that leaves the AVD folder', async () => {
  for (const avd of ['codync-x/../../other', 'codync-..', 'codync-a\\b']) await assert.rejects(() => deleteAvd(avd), /isn't a worktree emulator/)
})

test('stopping refuses personal devices', async () => {
  await assert.rejects(() => stopAvd('codync_api36'), /isn't a worktree emulator/)
})

test('sandbox cleanup checks the AVD again and stops only the requested emulator', { skip: process.platform === 'win32' }, () => {
  const home = mkdtempSync(join(tmpdir(), 'sandbox-adb-'))
  try {
    mkdirSync(join(home, 'platform-tools'))
    for (const tool of ['lsof', 'ss']) writeFileSync(join(home, tool), '#!/bin/sh\nexit 1\n', { mode: 0o755 })
    const root = join(home, 'checkout')
    const box = join(home, '.codync-dev-a')
    mkdirSync(box)
    writeFileSync(join(box, 'sandbox.json'), JSON.stringify({ worktree: root, port: 19390 }))
    writeFileSync(join(home, 'platform-tools/adb'), `#!/bin/sh
case "$*" in
  devices)
    if [ "$FAIL" = poll ] && [ -f "$HOME/stopped" ]; then exit 2; fi
    printf 'List of devices attached\\nemulator-5556\\tdevice\\n'
    if [ ! -f "$HOME/stopped" ]; then printf 'emulator-5554\\tdevice\\n'; fi ;;
  '-s emulator-5556 emu avd name') echo codync-b ;;
  '-s emulator-5554 emu avd name')
    if [ -n "$SWAP" ] && [ -f "$HOME/seen" ]; then echo codync-b; else echo codync-a; fi
    touch "$HOME/seen" ;;
  *kill) if [ "$FAIL" = kill ]; then exit 2; fi; echo "$*" >> "$HOME/stopped" ;;
esac
`, { mode: 0o755 })
    const run = (swap, fail = '') => execFileSync(process.execPath, [join(import.meta.dirname, 'stop-port.mjs'), '--sandbox', '--dir', root, '--name', 'a'], {
      env: { ...process.env, HOME: home, PATH: home + ':' + process.env.PATH, ANDROID_HOME: home, SWAP: swap, FAIL: fail }, stdio: 'pipe',
    })
    assert.throws(() => run('yes'), /changed before shutdown/)
    assert.equal(existsSync(join(home, 'stopped')), false)
    assert.throws(() => run('', 'kill'), /emu kill/)
    assert.throws(() => run('', 'poll'), /devices/)
    rmSync(join(home, 'stopped'))
    run('')
    run('')
    assert.equal(readFileSync(join(home, 'stopped'), 'utf8'), '-s emulator-5554 emu kill\n')
  } finally {
    rmSync(home, { recursive: true })
  }
})
