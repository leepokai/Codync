import assert from 'node:assert/strict'
import test from 'node:test'
import { EventEmitter } from 'node:events'
import { QuitLifecycle } from '../main/quit-lifecycle.ts'
import { updateAction, updateTip } from './update-action.ts'
import { deferred, settle } from './test-support/main-module.ts'
import { updaterFixture } from './test-support/updater.ts'

const release = { version: '2.11.3' }

for (const options of [{ packaged: false }, { main: false }]) {
  test(`development builds never check, download or install: ${JSON.stringify(options)}`, async () => {
    const f = updaterFixture(options)
    f.updates.check()
    await f.emit('update-downloaded', release)
    assert.equal(f.updates.state.supported, false)
    assert.equal(f.calls.check + f.calls.download + f.calls.install, 0)
    assert.equal(f.timers.size, 0)
  })
}

test('an idle macOS installer job whose update request is gone is removed, at launch and hourly', async () => {
  assert.equal(updaterFixture({ shipIt: { request: false, job: 'idle' } }).shipIt.removed, 1)
  for (const shipIt of [{ request: true, job: 'idle' }, { request: false, job: 'running' }, { request: false, job: 'none' }] as const) {
    assert.equal(updaterFixture({ shipIt }).shipIt.removed, 0, JSON.stringify(shipIt))
  }
  const f = updaterFixture()
  f.shipIt.request = false
  await f.tick(3600_000)
  assert.equal(f.shipIt.removed, 1)
})

test('manual check downloads with progress, then waits for Restart to update', async () => {
  const f = updaterFixture()
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  f.ipc.emit('updates:check')
  assert.equal(f.updates.state.checking, true)
  assert.equal(updateAction(f.updates.state).label, 'Checking…')
  assert.equal(f.handlers.get('updates:state')?.(), f.updates.state)
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 1)
  assert.equal(f.updates.state.availableVersion, release.version)
  assert.equal(f.updates.state.checking, false)
  assert.equal(f.updates.state.downloadPercent, 0, 'the download shows at once')
  await f.emit('download-progress', { percent: 42.7 })
  assert.deepEqual(updateAction(f.updates.state), { label: 'Downloading… 42%', enabled: false })
  f.updates.check()
  assert.equal(f.calls.check, 1, 'a click while downloading does nothing')
  await f.ready(release)
  assert.equal(f.updates.state.staged, true)
  assert.equal(f.updates.state.downloadPercent, null)
  assert.deepEqual(updateAction(f.updates.state), { label: 'Restart to update', enabled: true })
  assert.equal(f.calls.prepare, 0, 'a finished download never quits on its own')
  for (const window of [0, 1]) {
    const states = f.sent.filter((s) => s.window === window)
    assert.ok(states.every((s) => s.channel === 'updates:change'))
    assert.ok(states.some((s) => s.state.checking))
    assert.ok(states.some((s) => s.state.downloadPercent === 42))
    assert.ok(states.some((s) => s.state.staged))
  }
  f.updates.check()
  assert.equal(f.calls.prepare, 1)
  assert.equal(f.updates.state.installing, true)
  assert.equal(updateAction(f.updates.state).label, 'Restarting…')
  assert.equal(f.calls.install, 0, 'must wait until the host stops')
  stopped.resolve()
  await settle()
  assert.equal(f.calls.install, 1)
  assert.equal(f.preferences.get('updateRelaunchInFront'), true)
})

test('the Update badge downloads the release if needed, then restarts into it', async () => {
  const f = updaterFixture({ prefs: { updatesAutoDownload: false } })
  f.ipc.emit('updates:install')
  assert.equal(f.calls.check, 0, 'nothing to install before a release is found')
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 0)
  f.ipc.emit('updates:install')
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 1)
  await f.ready(release)
  assert.equal(f.calls.install, 1, 'restarts without a second click')
  assert.equal(f.preferences.get('updateRelaunchInFront'), true)
  assert.deepEqual({ ...f.preferences.get('updateInstalling') as object }, { version: release.version, from: '2.11.2', at: f.now(), onQuit: false })

  const staged = updaterFixture()
  await staged.ready(release)
  staged.ipc.emit('updates:install')
  await settle()
  assert.equal(staged.calls.check, 0)
  assert.equal(staged.calls.install, 1)
})

test('the Update badge clicked during an automatic download restarts once it finishes', async () => {
  const f = updaterFixture()
  await f.emit('update-available', release)
  await f.emit('download-progress', { percent: 30 })
  f.ipc.emit('updates:install')
  assert.equal(f.calls.check, 0, 'the running download continues')
  await f.ready(release)
  assert.equal(f.calls.install, 1)
})

test('another device asking this computer to update downloads the release and restarts into it once that interrupts no bot', async () => {
  const f = updaterFixture({ prefs: { updatesAutoDownload: false } })
  let upToDate = 0
  f.updates.on('upToDate', () => upToDate++)
  f.host.emit('updateRequested')
  await f.emit('update-not-available')
  assert.equal(upToDate, 0, 'nobody at this computer asked, so nothing says up to date')
  f.host.emit('updateRequested')
  assert.equal(f.calls.check, 2)
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 1, 'downloads even with automatic downloads off')
  f.behavior.focused = true
  f.behavior.hostIdle = false
  await f.ready(release)
  await f.tick(30_000)
  assert.equal(f.calls.prepare + f.calls.install, 0, 'a working bot is never stopped')
  f.behavior.hostIdle = true
  await f.tick(30_000)
  assert.equal(f.calls.install, 1, "doesn't wait for the person at this computer")
  assert.notEqual(f.preferences.get('updateRelaunchInFront'), true, 'the app comes back in the background')

  const staged = updaterFixture()
  staged.behavior.focused = true
  await staged.ready(release)
  staged.host.emit('updateRequested')
  await staged.tick(30_000)
  assert.equal(staged.calls.check, 0)
  assert.equal(staged.calls.install, 1)

  const lapsed = updaterFixture()
  lapsed.behavior.focused = true
  lapsed.behavior.hostIdle = false
  await lapsed.ready(release)
  lapsed.host.emit('updateRequested')
  lapsed.advance(10 * 60_000)
  lapsed.behavior.hostIdle = true
  await lapsed.tick(30_000)
  assert.equal(lapsed.calls.install, 0, 'a request that lapsed waits for the person again')
})

const asked = { version: release.version, from: '2.11.2', at: Date.UTC(2026, 9, 9) - 60_000 }
/** A line of macOS's installer, `after` milliseconds from when it was asked. Swedish writes a date as it does, in local time. */
const logged = (text: string, after = 30_000) => `${new Date(asked.at + after).toLocaleString('sv')}.401 ShipIt[5463:14075] ${text}\n`
/** What it leaves as it gives up. */
const gaveUp = (code: number, after?: number) => logged(`Installation error: Error Domain=NSPOSIXErrorDomain Code=${code} "x" UserInfo={}`, after)

test('an older copy opened while the installer runs quits and reopens the app once it stops', () => {
  const f = updaterFixture({ prefs: { updateInstalling: asked }, shipIt: { request: true, job: 'running' } })
  assert.equal(f.yielded, true)
  assert.deepEqual(f.preferences.get('updateInstalling'), asked, 'the copy that opens next still learns how it ended')
  assert.deepEqual(f.spawned.map((args) => args.slice(2)), [['com.pokai.Codync.ShipIt', '/Applications/Codync.app']])
  for (const [name, marker, job] of [
    ['the release itself', { ...asked, from: '2.11.1' }, 'running'],
    ['asked too long ago', { ...asked, at: asked.at - 61_000 }, 'running'],
    ['installer idle', asked, 'idle'],
    ['installer gone', asked, 'none'],
  ] as const) {
    const opened = updaterFixture({ prefs: { updateInstalling: marker }, shipIt: { request: true, job } })
    assert.equal(opened.yielded, false, name)
    assert.equal(opened.preferences.get('updateInstalling'), undefined, name)
    assert.deepEqual(opened.spawned, [], name)
  }
})

test('an app that opens again without the release it closed for says so, reports why and offers it again', async () => {
  const f = updaterFixture({ prefs: { updateInstalling: asked, updateRelaunchInFront: true }, shipIt: { request: true, job: 'idle', log: gaveUp(13) } })
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'swap', error: 'permission', manual: true }])
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: true }, 'the person who chose it is told at once')
  assert.deepEqual(updateAction(f.updates.state), { label: `Update to ${release.version}`, enabled: true })
  assert.match(updateTip(f.updates.state), /^The update didn't install\. Try again/, 'the Update badge says so on hover')
  assert.equal(f.preferences.get('updateInstalling'), undefined, 'said once')
  f.updates.installNow()
  assert.equal(f.updates.state.error, null)
  await f.emit('update-available', release)
  assert.equal(f.updates.state.error, null)
  assert.equal(updateTip(f.updates.state), 'Downloading… 0%')
  await f.ready(release)
  assert.equal(f.calls.install, 1)

  const silent = updaterFixture({ prefs: { updateInstalling: asked } })
  assert.deepEqual(silent.tracked, [{ event: 'app_update_failed', stage: 'swap', error: 'not_run', manual: false }], 'an installer that left no log never ran')
  assert.deepEqual(silent.problem(), { kind: 'notInstalled', chosen: false }, 'nobody chose it, so nothing pops up')
})

test("an app starts, and says the release did not install, also when the installer's log is gone or can't be read", () => {
  for (const [code, error] of [['ENOENT', 'not_run'], ['EACCES', 'other']] as const) {
    const log = Object.assign(new Error(`${code}: ShipIt_stderr.log`), { code })
    const f = updaterFixture({ prefs: { updateInstalling: asked }, shipIt: { request: true, job: 'idle', log } })
    assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'swap', error, manual: false }])
    assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: false })
  }
})

test("why a release is not in place is read at the end of the installer's log, and never from an install before it", () => {
  const reported = (log: string) => updaterFixture({ prefs: { updateInstalling: asked }, shipIt: { request: true, job: 'idle', log } }).tracked
  const earlier = gaveUp(13, -3600_000)
  assert.deepEqual(reported(earlier), [{ event: 'app_update_failed', stage: 'swap', error: 'not_run', manual: false }])
  // An installer that failed for a long time leaves more than the 64 KB that are read.
  assert.deepEqual(reported(earlier.repeat(1000) + gaveUp(28)), [{ event: 'app_update_failed', stage: 'swap', error: 'disk_full', manual: false }])
})

test('a release that failed to install waits until someone asks for it again; a newer one goes on by itself', async () => {
  // The start after the failure, then a check the app does by itself.
  const failed = async () => {
    const f = updaterFixture({ prefs: { updateInstalling: asked } })
    await f.tick(30_000)
    await f.emit('update-available', release)
    assert.equal(f.calls.download, 0, 'macOS would install a downloaded one on the next Quit')
    assert.deepEqual([f.updates.state.availableVersion, f.problem()], [release.version, { kind: 'notInstalled', chosen: false }])
    return f
  }
  const later = await failed()
  const restarted = updaterFixture({ prefs: Object.fromEntries(later.preferences) })
  await restarted.tick(30_000)
  await restarted.emit('update-available', release)
  assert.equal(restarted.calls.download, 0, 'nor after another start')
  assert.deepEqual(restarted.problem(), { kind: 'notInstalled', chosen: false }, 'which says why, and pops nothing up')
  await restarted.emit('update-available', { version: '2.11.4' })
  assert.equal(restarted.calls.download, 1)
  assert.equal(restarted.updates.state.error, null)
  await restarted.ready({ version: '2.11.4' })
  await restarted.tick(30_000)
  assert.equal(restarted.calls.install, 1)

  const update = await failed()
  update.updates.installNow()
  await update.emit('update-available', release)
  await update.ready(release)
  assert.equal(update.calls.install, 1)

  const check = await failed()
  check.updates.check()
  await check.emit('update-available', release)
  assert.equal(check.calls.download, 1)
  await check.ready(release)
  await check.tick(30_000)
  assert.equal(check.calls.install, 0, 'it never closes the app by itself again')
  check.updates.check()
  await settle()
  assert.equal(check.calls.install, 1)

  const phone = await failed()
  phone.host.emit('updateRequested')
  await phone.emit('update-available', release)
  await phone.ready(release)
  await phone.tick(30_000)
  assert.equal(phone.calls.install, 1)
})

test('a release still installs by itself after a shutdown stopped its install; one the app closed for, or that failed, waits', async () => {
  // The app closes with the release ready, and opens again a minute later without it, as the installer's log tells.
  const closed = async (how: 'quit' | 'idle', log: string) => {
    const before = updaterFixture()
    before.advance(asked.at - before.now())
    await before.ready(release)
    if (how === 'idle') await before.tick(30_000)
    else before.app.emit('before-quit', { preventDefault() {} })
    await settle()
    const f = updaterFixture({ prefs: Object.fromEntries(before.preferences), shipIt: { request: true, job: 'none', log } })
    assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: false }, 'it always says so')
    await f.tick(30_000)
    await f.emit('update-available', release)
    return f
  }
  const began = logged('Beginning installation')
  for (const [stopped, log, error] of [
    ['at work', began, 'interrupted'],
    ['before it began', '', 'not_run'],
    ['by Codync opened again meanwhile', logged('Installation cancelled: Error Domain=SQRLInstallerErrorDomain Code=-9 "x"'), 'app_running'],
  ] as const) {
    const f = await closed('quit', log)
    assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'swap', error, manual: false }], stopped)
    assert.equal(f.calls.download, 1, stopped)
    await f.ready(release)
    await f.tick(30_000)
    assert.equal(f.calls.install, 1, stopped)
  }
  assert.equal((await closed('idle', began)).calls.download, 0, 'or the app would close for it every day')
  assert.equal((await closed('quit', began + gaveUp(13))).calls.download, 0, 'the installer itself gave up')
})

test('what was said of an update stays while the app checks by itself, also when that check fails, and goes once there is no release', async () => {
  const f = updaterFixture({ prefs: { updateInstalling: asked, updateRelaunchInFront: true } })
  const said = { kind: 'notInstalled', chosen: true }
  await f.tick(30_000)
  assert.equal(f.updates.state.checking, true)
  assert.deepEqual(f.problem(), said, 'or its dialog would close by itself, and come back once the check ends')
  await f.emit('error', new Error('network disconnected'))
  assert.deepEqual(f.problem(), said)
  f.advance(24 * 3600_000)
  await f.tick(3600_000)
  await f.emit('update-not-available')
  assert.equal(f.calls.check, 2)
  assert.deepEqual([f.updates.state.availableVersion, f.problem()], [null, null])
})

test("the advice to move Codync stays when the app's own check finds the release that failed again", async () => {
  const f = updaterFixture({ prefs: { updateInstalling: asked, updateRelaunchInFront: true }, shipIt: { request: true, job: 'idle', log: gaveUp(30) } })
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: true })
  await f.tick(30_000)
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 0)
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: true })
})

test("what a failed check said makes way for the release that did not install, once the app's own check finds it again", async () => {
  const f = updaterFixture({ prefs: { updateInstalling: asked } })
  f.updates.check()
  await f.emit('error', new Error('network disconnected'))
  assert.deepEqual(f.problem(), { kind: 'failed', message: 'network disconnected' })
  f.advance(24 * 3600_000)
  await f.tick(3600_000)
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 0)
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: false }, 'or Settings would say that this check failed too')
})

test('a failed download, or a host that does not stop, is never told as the update that did not install before it', async () => {
  // The person chose 2.11.3, which didn't install; the app has found 2.11.4 by itself since.
  const newer = { version: '2.11.4' }
  const found = async () => {
    const f = updaterFixture({ prefs: { updateInstalling: asked, updateRelaunchInFront: true } })
    await f.tick(30_000)
    await f.emit('update-available', newer)
    return f
  }
  const offline = await found()
  offline.updates.installNow()
  await offline.emit('error', new Error('network disconnected'))
  assert.deepEqual(offline.problem(), { kind: 'failed', message: 'network disconnected' })

  const quit = await found()
  await quit.ready(newer)
  quit.behavior.prepare = async () => { throw new Error('stop failed') }
  quit.app.emit('before-quit', { preventDefault() {} })
  await settle()
  assert.deepEqual(quit.problem(), { kind: 'failed', message: 'Update paused: stop failed' })
})

test('an app that opens as the release, or as any other version, says nothing about the install', () => {
  for (const version of [release.version, '2.12.0']) {
    const f = updaterFixture({ version, prefs: { updateInstalling: asked } })
    assert.deepEqual(f.tracked, [])
    assert.equal(f.updates.state.error, null)
    assert.equal(f.preferences.get('updateInstalling'), undefined)
  }
})

for (const platform of ['win32', 'linux'] as const) {
  const failure = (manual: boolean) => ({ event: 'app_update_failed', stage: 'swap', error: 'other', manual })

  test(`on ${platform}, where nothing tells whether the installer still runs, an old copy opened within two minutes waits as long before it says the release did not install`, async () => {
    for (const chosen of [true, false]) {
      const f = updaterFixture({ platform, prefs: { updateInstalling: asked, updateRelaunchInFront: chosen } })
      assert.deepEqual([f.tracked, f.updates.state.error], [[], null])
      f.advance(120_000)
      await f.tick(120_000)
      assert.deepEqual(f.tracked, [failure(chosen)])
      assert.deepEqual([f.updates.state.availableVersion, f.problem()], [release.version, { kind: 'notInstalled', chosen }])
    }
    const later = updaterFixture({ platform, prefs: { updateInstalling: { ...asked, at: asked.at - 60_000 } } })
    assert.deepEqual(later.tracked, [failure(false)], 'opened after that, it says so at once')
  })

  test(`on ${platform} an old copy closed before that says so at its next start, also when a check failed meanwhile`, async () => {
    const f = updaterFixture({ platform, prefs: { updateInstalling: asked, updateRelaunchInFront: true } })
    await f.emit('error', new Error('network disconnected'))
    const kept = Object.fromEntries(f.preferences)
    const next = updaterFixture({ platform, prefs: { ...kept, updateInstalling: { ...kept.updateInstalling as object, at: asked.at - 60_000 } } })
    assert.deepEqual(next.tracked, [failure(true)])
    assert.deepEqual(next.problem(), { kind: 'notInstalled', chosen: true })
  })

  test(`on ${platform} an old copy that still waits says nothing yet and never gets the release by itself, also when a check was due; a newer one goes on`, async () => {
    const f = updaterFixture({ platform, prefs: { updateInstalling: asked } })
    let latest = release
    f.behavior.check = async () => { f.updater.emit('update-available', latest) }
    const now = () => [f.problem(), f.calls.download]
    await f.tick(30_000)
    assert.deepEqual(now(), [null, 0], 'the installer may still be at work')
    f.advance(120_000)
    await f.tick(120_000)
    const said = [{ kind: 'notInstalled', chosen: false }, 0]
    assert.deepEqual(now(), said)
    await f.tick(3600_000)
    assert.equal(f.calls.check, 1, 'the check that was due')
    assert.deepEqual(now(), said)
    f.advance(24 * 3600_000)
    latest = { version: '2.11.4' }
    await f.tick(3600_000)
    assert.deepEqual(now(), [null, 1])
  })

  test(`on ${platform} someone who tries again during that wait is told how that goes instead, and the update that did not install is still reported`, async () => {
    // Check for updates during the wait, how far that gets, and what the app says once the wait is over.
    const told = async (goes: (f: ReturnType<typeof updaterFixture>) => Promise<void>) => {
      const f = updaterFixture({ platform, prefs: { updateInstalling: asked, updateRelaunchInFront: true } })
      f.updates.check()
      await goes(f)
      f.advance(120_000)
      await f.tick(120_000)
      assert.deepEqual(f.tracked.at(-1), failure(true))
      return [updateAction(f.updates.state).label, f.problem()]
    }
    assert.deepEqual(await told(async () => {}), ['Checking…', null])
    assert.deepEqual(await told((f) => f.emit('update-available', release)), ['Downloading… 0%', null])
    assert.deepEqual(await told((f) => f.ready(release)), ['Restart to update', null])
    assert.deepEqual(await told((f) => f.emit('error', new Error('network disconnected'))), [`Update to ${release.version}`, { kind: 'failed', message: 'network disconnected' }])
  })

  test(`on ${platform} nobody is told to move Codync to the Applications folder, which only a Mac has, when its disk can't be written`, async () => {
    const f = updaterFixture({ platform })
    await f.ready(release)
    // As electron-updater does when it can't delete the old AppImage.
    f.behavior.install = () => { f.updater.emit('error', Object.assign(new Error("EROFS: read-only file system, unlink '/media/Codync.AppImage'"), { code: 'EROFS' })) }
    f.updates.check()
    await settle()
    assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'install', error: 'read_only', manual: true }])
    assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: true })
  })
}

test('the app relaunched by a chosen restart opens its own bundle once to come forward', () => {
  const relaunched = updaterFixture({ prefs: { updateRelaunchInFront: true } })
  assert.deepEqual(relaunched.opened, ['/Applications/Codync.app'])
  assert.equal(relaunched.preferences.get('updateRelaunchInFront'), false)
  assert.deepEqual(updaterFixture().opened, [])
  for (const platform of ['win32', 'linux'] as const) {
    assert.deepEqual(updaterFixture({ platform, prefs: { updateRelaunchInFront: true } }).opened, [], `on ${platform} that would open a folder`)
  }
})

test('latest version records the last check without downloading or stopping the host', async () => {
  const f = updaterFixture()
  let upToDate = 0
  f.updates.on('upToDate', () => upToDate++)
  f.updates.check()
  await f.emit('update-not-available')
  assert.equal(upToDate, 1, 'the check the person asked for says so')
  assert.equal(f.updates.state.checking, false)
  assert.equal(f.updates.state.availableVersion, null)
  assert.equal(f.preferences.get('updatesLastCheck'), f.updates.state.lastCheck)
  assert.equal(f.calls.download + f.calls.prepare + f.calls.install, 0)
})

test('a latest release whose build is still uploading counts as up to date, not an error', async () => {
  const f = updaterFixture()
  let upToDate = 0
  f.updates.on('upToDate', () => upToDate++)
  f.updates.check()
  await f.emit('error', Object.assign(new Error('Cannot find latest-mac.yml in the latest release artifacts'), { code: 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND' }))
  assert.equal(upToDate, 1)
  assert.equal(f.updates.state.error, null)
  assert.equal(f.updates.state.checking, false)
  assert.equal(f.updates.state.availableVersion, null)
  assert.equal(f.calls.download, 0)
})

test('host stop failure preserves the staged release, reports an error and permits retry', async () => {
  const f = updaterFixture()
  f.behavior.prepare = async () => { throw new Error('stop failed') }
  await f.ready(release)
  f.updates.check()
  await settle()
  assert.equal(f.calls.install, 0)
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'failed', message: 'Update paused: stop failed' })
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'prepare', error: 'other', manual: true }])
  assert.equal(f.updates.state.staged, true)
  f.behavior.prepare = async () => {}
  f.updates.check()
  await settle()
  assert.equal(f.calls.prepare, 2)
  assert.equal(f.calls.install, 1)
  assert.equal(f.updates.state.error, null)
  assert.equal(f.calls.download, 0, 'retry uses the staged archive')
})

test('installer error restarts the stopped host and retry prepares it again', async () => {
  const f = updaterFixture()
  await f.ready(release)
  f.updates.check()
  await settle()
  assert.deepEqual({ ...f.preferences.get('updateInstalling') as object }, { version: release.version, from: '2.11.2', at: f.now(), onQuit: false })
  await f.emit('error', new Error('signature rejected'))
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'install', error: 'signature', manual: true }])
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: true })
  assert.equal(f.updates.state.installing, false)
  assert.equal(f.preferences.get('updateRelaunchInFront'), false)
  assert.equal(f.preferences.get('updateInstalling'), undefined)
  f.updates.check()
  assert.equal(f.updates.state.error, null, 'a new try, so its own failure is told again')
  await settle()
  assert.equal(f.calls.prepare, 2)
  assert.equal(f.calls.install, 2)
})

test('a finished download is ready only once macOS has unpacked it, and a restart asked for meanwhile waits with the host running', async () => {
  const f = updaterFixture()
  await f.emit('update-available', release)
  await f.emit('update-downloaded', release)
  assert.equal(f.updates.state.staged, false)
  assert.deepEqual(updateAction(f.updates.state), { label: 'Downloading… 100%', enabled: false })
  f.app.emit('before-quit', { preventDefault: () => assert.fail('nothing is ready to install, so Quit just quits') })
  f.updates.installNow()
  await settle()
  assert.equal(f.calls.prepare, 0, 'the host keeps running')
  await f.unpacked()
  assert.equal(f.calls.prepare, 1)
  assert.equal(f.calls.install, 1)

  for (const platform of ['win32', 'linux'] as const) {
    const other = updaterFixture({ platform })
    await other.emit('update-downloaded', release)
    assert.equal(other.updates.state.staged, true, platform)
  }
})

test('an update macOS refuses to unpack leaves the host running, says what to do and can be tried again', async () => {
  const f = updaterFixture()
  const refuse = async () => {
    await f.emit('update-available', release)
    await f.emit('update-downloaded', release)
    // The installer's error, then the same one from the download that waited for the installer.
    const error = new Error('Cannot update while running on a read-only volume. The application is on a read-only volume.')
    await f.emit('error', error)
    await f.emit('error', error)
  }
  await refuse()
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'unpack', error: 'read_only', manual: false }])
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: false }, 'nobody chose it, so nothing pops up')
  assert.match(updateTip(f.updates.state), /Move it to the Applications folder/, 'the Update badge says so on hover')
  assert.deepEqual(updateAction(f.updates.state), { label: `Update to ${release.version}`, enabled: true })
  f.updates.installNow()
  assert.equal(f.calls.check, 1, 'starts over instead of waiting for an update the installer no longer has')
  await refuse()
  assert.deepEqual(f.tracked[1], { event: 'app_update_failed', stage: 'unpack', error: 'read_only', manual: true })
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: true })
  f.updates.check()
  await refuse()
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: true }, 'Check for updates is answered too')
  assert.equal(f.updates.state.installing, false)
  assert.equal(f.calls.prepare + f.calls.install, 0, 'the host never stops for it')
  // Moved to Applications, it updates by itself again: the release itself never failed.
  const moved = updaterFixture({ prefs: Object.fromEntries(f.preferences) })
  await moved.emit('update-available', release)
  assert.equal(moved.calls.download, 1)
})

test('a check that fails after macOS refused an update is told as that check, not as another refusal', async () => {
  const f = updaterFixture()
  await f.emit('update-available', release)
  await f.emit('update-downloaded', release)
  await f.emit('error', new Error('Cannot update while running on a read-only volume.'))
  assert.deepEqual(f.problem(), { kind: 'mustMove', chosen: false })
  f.updates.check()
  await f.emit('error', new Error('network disconnected'))
  assert.deepEqual(f.tracked[1], { event: 'app_update_failed', stage: 'check', error: 'network', manual: true })
  assert.deepEqual(f.problem(), { kind: 'failed', message: 'network disconnected' })
})

test('download errors are visible for manual checks without restarting a running host', async () => {
  const f = updaterFixture()
  f.updates.check()
  await f.emit('update-available', release)
  await f.emit('error', new Error('network disconnected'))
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'download', error: 'network', manual: true }], 'a category, never the message')
  assert.deepEqual(f.problem(), { kind: 'failed', message: 'network disconnected' })
  assert.equal(updateTip(f.updates.state), `Update to ${release.version}`, "the system's words are only in Settings")
  assert.equal(f.updates.state.checking, false)
  assert.equal(f.calls.prepare + f.calls.resume + f.calls.install, 0)
  f.updates.check()
  assert.equal(f.updates.state.error, null)
  assert.equal(f.calls.check, 2)
})

test('a failed scheduled check is reported as a check nobody started', async () => {
  const f = updaterFixture()
  await f.tick(30_000)
  await f.emit('error', Object.assign(new Error('getaddrinfo ENOTFOUND github.com'), { code: 'ENOTFOUND' }))
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'check', error: 'network', manual: false }])
  assert.equal(f.updates.state.error, null, 'scheduled checks stay silent')
})

test('normal Quit without a staged update leaves the host alone', () => {
  const f = updaterFixture()
  let prevented = false
  f.app.emit('before-quit', { preventDefault: () => { prevented = true } })
  assert.equal(prevented, false)
  assert.equal(f.calls.prepare, 0)
})

test('Quit with a staged update waits for the host then retries Quit once', async () => {
  const f = updaterFixture()
  await f.ready(release)
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  let prevented = false
  f.app.emit('before-quit', { preventDefault: () => { prevented = true } })
  assert.equal(prevented, true)
  assert.equal(f.calls.quit, 0)
  stopped.resolve()
  await settle()
  assert.equal(f.calls.quit, 1)
  assert.equal(f.calls.install, 0)
  assert.deepEqual({ ...f.preferences.get('updateInstalling') as object }, { version: release.version, from: '2.11.2', at: f.now(), onQuit: true }, 'an old copy opened while it installs yields')
  f.app.emit('before-quit', { preventDefault: () => assert.fail('prepared Quit must proceed') })
})

test('failed preparation cancels Quit and reports a retryable error', async () => {
  const f = updaterFixture()
  const lifecycle = new QuitLifecycle(f.app, new EventEmitter())
  f.updates.on('quitCanceled', () => lifecycle.cancelQuit())
  await f.ready(release)
  f.behavior.prepare = async () => { throw new Error('busy') }
  f.app.emit('before-quit', { preventDefault() {} })
  assert.equal(lifecycle.isQuitting, true)
  await settle()
  assert.equal(f.calls.quit, 0)
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'failed', message: 'Update paused: busy' })
  assert.equal(lifecycle.isQuitting, false, 'the app keeps running, so its helpers crashing are reported again')
})

test('automatic checks respect opt-out and run daily after the startup check', async () => {
  const f = updaterFixture()
  let upToDate = 0
  f.updates.on('upToDate', () => upToDate++)
  await f.tick(30_000)
  assert.equal(f.calls.check, 1)
  await f.emit('update-not-available')
  assert.equal(upToDate, 0, 'scheduled checks stay silent')
  f.advance(3600_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 1)
  f.advance(23 * 3600_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 2)
  await f.emit('update-not-available')
  f.updates.setAutoCheck(false)
  f.advance(24 * 3600_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 2)
  assert.equal(f.preferences.get('updatesAutoCheck'), false)
})

test('background discovery downloads by default and not once automatic download is off', async () => {
  const f = updaterFixture()
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 1)
  f.ipc.emit('updates:autoDownload', {}, false)
  await f.emit('update-available', release)
  assert.equal(f.calls.download, 1)
  assert.equal(f.preferences.get('updatesAutoDownload'), false)
})

for (const block of ['disabled', 'focused', 'recentInput', 'busyHost'] as const) {
  test(`automatic install waits while ${block}, then installs once idle`, async () => {
    const f = updaterFixture({ prefs: { updatesAutoDownload: true } })
    if (block === 'disabled') f.updates.setAutoDownload(false)
    if (block === 'focused') f.behavior.focused = true
    if (block === 'recentInput') f.behavior.idleSeconds = 599
    if (block === 'busyHost') f.behavior.hostIdle = false
    await f.ready(release)
    await f.tick(30_000)
    assert.equal(f.calls.prepare + f.calls.install, 0)
    f.updates.setAutoDownload(true)
    f.behavior.focused = false
    f.behavior.idleSeconds = 600
    f.behavior.hostIdle = true
    await f.tick(30_000)
    await f.tick(30_000)
    assert.equal(f.calls.prepare, 1)
    assert.equal(f.calls.install, 1)
  })
}

test('repeated clicks during host shutdown must invoke the installer once', async () => {
  const f = updaterFixture()
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  f.updates.check()
  await f.ready(release)
  f.updates.check()
  f.updates.check()
  stopped.resolve()
  await settle()
  assert.equal(f.calls.prepare, 1)
  assert.equal(f.calls.install, 1)
})

test('an updater error during host shutdown cancels installation and restores the host', async () => {
  const f = updaterFixture()
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  await f.ready(release)
  f.updates.check()
  await f.emit('error', new Error('invalid archive'))
  stopped.resolve()
  await settle()
  assert.equal(f.calls.install, 0)
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: true })
})

test('a synchronous installer failure restores the host and permits retry', async () => {
  const f = updaterFixture()
  f.behavior.install = () => { throw new Error('installer unavailable') }
  await f.ready(release)
  f.updates.check()
  await settle()
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: true })
  f.behavior.install = () => {}
  f.updates.check()
  await settle()
  assert.equal(f.calls.prepare, 2)
  assert.equal(f.calls.install, 2)
})

test('an update error while preparing a normal Quit prevents that Quit', async () => {
  const f = updaterFixture()
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  await f.ready(release)
  f.app.emit('before-quit', { preventDefault() {} })
  await f.emit('error', new Error('archive removed'))
  stopped.resolve()
  await settle()
  assert.equal(f.calls.quit, 0)
  assert.equal(f.calls.resume, 1)
  assert.deepEqual(f.problem(), { kind: 'notInstalled', chosen: false })
})

test('manual installation crosses the native quit boundary after stopping the host', async () => {
  const f = updaterFixture()
  const nativeUpdater = new EventEmitter()
  const lifecycle = new QuitLifecycle(f.app, nativeUpdater)
  const stopped = deferred()
  f.behavior.prepare = () => stopped.promise
  let closed = false
  f.behavior.install = () => {
    nativeUpdater.emit('before-quit-for-update')
    lifecycle.closeToBackground(
      { preventDefault: () => assert.fail('native update must close the window') },
      () => assert.fail('native update must not hide the window'),
    )
    closed = true
    f.app.emit('before-quit', { preventDefault: () => assert.fail('host has already stopped') })
  }
  await f.ready(release)
  f.updates.check()
  await settle()
  assert.equal(closed, false)
  stopped.resolve()
  await settle()
  assert.equal(closed, true)
  assert.equal(f.calls.install, 1)
})

test('choosing Update during a scheduled download makes its failure manual', async () => {
  const f = updaterFixture()
  await f.tick(30_000)
  await f.emit('update-available', release)
  f.updates.installNow()
  await f.emit('error', Object.assign(new Error('offline'), { code: 'ENOTFOUND' }))
  assert.deepEqual(f.tracked, [{ event: 'app_update_failed', stage: 'download', error: 'network', manual: true }])
})

test('a press that failed is over: the release found later waits until idle, and a failure nobody here asked for is not counted as theirs', async () => {
  const update = updaterFixture()
  await update.emit('update-available', release)
  update.updates.installNow()
  await update.emit('error', new Error('network disconnected'))
  update.advance(24 * 3600_000)
  await update.tick(3600_000)
  await update.emit('update-available', release)
  await update.ready(release)
  assert.equal(update.calls.install, 0, 'it never restarts for the press of the day before')
  await update.tick(30_000)
  assert.equal(update.calls.install, 1)

  const check = updaterFixture()
  check.updates.check()
  await check.emit('error', new Error('network disconnected'))
  check.host.emit('updateRequested')
  await check.emit('error', new Error('network disconnected'))
  const failure = { event: 'app_update_failed', stage: 'check', error: 'network' }
  assert.deepEqual(check.tracked, [{ ...failure, manual: true }, { ...failure, manual: false }])
})

test('distributed Dev polls its own feed hourly, never on a host request', async () => {
  const f = updaterFixture({ main: false, version: '2.67.0-dev.123.2' })
  assert.equal(f.preferences.get('feed'), 'custom')
  assert.equal(f.host.listenerCount('updateRequested'), 0)
  await f.tick(30_000)
  assert.equal(f.calls.check, 1)
  await f.emit('update-not-available')
  f.advance(30 * 60_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 1)
  f.advance(30 * 60_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 2)
})

test('Dev manual check works with polling off and local builds stay disabled', async () => {
  const f = updaterFixture({ main: false, version: '2.67.0-dev.123.2', prefs: { updatesAutoCheck: false } })
  await f.tick(30_000)
  await f.tick(3600_000)
  assert.equal(f.calls.check, 0)
  f.ipc.emit('updates:check')
  assert.equal(f.calls.check, 1)
  await f.emit('update-available', { version: '2.67.0-dev.123.3' })
  assert.equal(f.calls.download, 1)
  assert.equal(updaterFixture({ main: false }).updates.state.supported, false)
})
