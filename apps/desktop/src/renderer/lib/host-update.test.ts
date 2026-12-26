import assert from 'node:assert/strict'
import { test } from 'node:test'
import { CloudUpdateWait, HOST_UPDATE_WAIT, appUpdateDetail, hostVersionLine, offerHostUpdate, updateNeededText, type HostUpdateOffer } from './host-update.ts'
import { testLanguage } from './test-language.ts'

test('a cloud update that never lands stops reading as updating after its wait (#802)', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const seen: boolean[] = []
  const wait = new CloudUpdateWait((stalled) => seen.push(stalled))
  wait.note(true)
  t.mock.timers.tick(HOST_UPDATE_WAIT - 1)
  assert.deepEqual(seen, [false])
  t.mock.timers.tick(1)
  assert.deepEqual(seen, [false, true])
  // Back on the host this app needs: nothing is stalled, and a later wait starts over.
  wait.note(false)
  wait.note(true)
  t.mock.timers.tick(HOST_UPDATE_WAIT - 1)
  assert.deepEqual(seen, [false, true, false, false])
  wait.stop()
  t.mock.timers.tick(1)
  assert.deepEqual(seen, [false, true, false, false])
  assert.equal(updateNeededText.cloudStalled('2.26.0'),
    "Your cloud computer hasn't moved to Codync 2.26.0 or newer yet. This app keeps trying; if it stays like this, use Report an issue in Settings.")
})

test('an update asked from here runs for a while, then is offered again', () => {
  const requested = { kind: 'requested', at: 1_000_000 } as const
  assert.deepEqual(offerHostUpdate(null, true, requested.at), { kind: 'available', last: null })
  assert.deepEqual(offerHostUpdate(requested, true, requested.at + HOST_UPDATE_WAIT - 1), { kind: 'updating' })
  assert.deepEqual(offerHostUpdate(requested, true, requested.at + HOST_UPDATE_WAIT), { kind: 'available', last: requested })
})

test('a refused update is offered again with why; a computer that cannot update from here is not', () => {
  const failed = { kind: 'failed', message: 'A bot is working on this computer. Update it once the bot is done.' } as const
  assert.deepEqual(offerHostUpdate(failed, true), { kind: 'available', last: failed })
  assert.deepEqual(offerHostUpdate(null, false), { kind: 'unavailable' })
})

test('the Codync row offers a newer release, says it is current, or makes no claim', (t) => {
  testLanguage(t, 'en-US')
  const line = (latest: string | null, offer: HostUpdateOffer) => hostVersionLine('2.28.0', latest, null, offer, 'Mac', 'macos')
  const available = { kind: 'available', last: null } as const
  assert.deepEqual(line('2.28.0', available), { version: '2.28.0', detail: ['Up to date'], warns: false, accessory: null })
  assert.deepEqual(line(null, available).detail, [])
  assert.deepEqual(line('2.29.0', available),
    { version: '2.28.0', detail: ['Version 2.29.0 is available.'], warns: false, accessory: { kind: 'button', title: 'Update' } })
  assert.deepEqual(line('2.29.0', { kind: 'unavailable' }).detail,
    ['Version 2.29.0 is available.', 'Open Codync on that Mac and choose Check for Updates.'])
  assert.deepEqual(line('2.29.0', { kind: 'updating' }).accessory, { kind: 'updating' })
})

test('an update offered to a computer that keeps its bots working says so', (t) => {
  testLanguage(t, 'en-US')
  const line = (keepsWork: boolean) => hostVersionLine('2.56.0', '2.57.0', null, { kind: 'available', last: null }, 'Mac', 'macos', false, keepsWork)
  assert.deepEqual(line(true).detail, ['Version 2.57.0 is available.', "Bots and threads won't be interrupted."])
  assert.deepEqual(line(false).detail, ['Version 2.57.0 is available.'])
})

test("the app's Version row says bots keep working only while an update waits on a computer that keeps them", (t) => {
  testLanguage(t, 'en-US')
  assert.equal(appUpdateDetail('2.57.0', true, 'Last checked today'), "Bots and threads won't be interrupted.")
  assert.equal(appUpdateDetail('2.57.0', false, 'Last checked today'), 'Last checked today')
  assert.equal(appUpdateDetail(null, true, 'Last checked today'), 'Last checked today')
})

test('a Codync Cloud computer says the cloud updates it, not how to update it by hand', (t) => {
  testLanguage(t, 'en-US')
  assert.deepEqual(hostVersionLine('2.28.0', '2.29.0', null, { kind: 'unavailable' }, 'Cloud', 'linux', true).detail,
    ['Version 2.29.0 is available.', 'Codync Cloud updates it before it next sleeps.'])
})

test('a computer too old for this app, or an update that did not take, is a problem', (t) => {
  testLanguage(t, 'en-US')
  const behind = { kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' } as const
  assert.deepEqual(hostVersionLine('2.20.0', null, behind, { kind: 'available', last: null }, 'Mac', 'linux'),
    { version: '2.20.0', detail: ['Mac needs Codync 2.26.0 or newer.'], warns: true, accessory: { kind: 'button', title: 'Update' } })
  const stalled = hostVersionLine('2.28.0', '2.29.0', null, { kind: 'available', last: { kind: 'requested', at: 0 } }, 'Mac', 'macos')
  assert.deepEqual(stalled, {
    version: '2.28.0', detail: ["Mac didn't finish updating. Try again, or update Codync on that computer."], warns: true,
    accessory: { kind: 'button', title: 'Try again' },
  })
})
test('a computer that turned the handshake down without its version is named without one', () => {
  assert.equal(updateNeededText.detail({ kind: 'updateHost', version: null, minimum: '2.58.1' }, 'Mac', 'linux'), 'Mac needs Codync 2.58.1 or newer. Run codync-host update there.')
})

test('the Chinese notice names which side has to update', (t) => {
  testLanguage(t, 'zh-Hans')
  const app = updateNeededText.detail({ kind: 'updateApp', minimum: '2.45.1' }, 'Mac', 'macos')
  assert.equal(app, '本机这个 App 需要升级到 2.45.1 或更高版本（Mac 的要求）。')
  const host = updateNeededText.detail({ kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' }, 'Mac', 'linux')
  assert.ok(host.startsWith('Mac 上的 Codync 是 2.20.0；需要把那台电脑上的 Codync 升级到 2.26.0 或更高版本。'), host)
  const cloud = updateNeededText.detail({ kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' }, 'Cloud', 'linux', true, true)
  assert.equal(cloud, '你的云端电脑正在升级到 Codync 2.26.0 或更高版本；完成后这个 App 会自动重连。')
  assert.equal(hostVersionLine('2.20.0', null, { kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' }, { kind: 'available', last: null }, 'Mac', 'linux').detail[0],
    'Mac 需要 Codync 2.26.0 或更高版本。')
  assert.equal(updateNeededText.title({ kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' }, 'Cloud', true), '你的云端电脑正在升级…')
  const stalled = hostVersionLine('2.28.0', '2.29.0', null, { kind: 'available', last: { kind: 'requested', at: 0 } }, 'Mac', 'macos')
  assert.equal(stalled.detail[0], 'Mac 没有完成更新。请再试一次，或在那台电脑上更新 Codync。')
  assert.deepEqual(stalled.accessory, { kind: 'button', title: '再试一次' })
  const refused = { kind: 'failed', message: 'An update is already starting.' } as const
  assert.equal(updateNeededText.notUpdated(refused, 'Mac'), '更新已经在启动了。')
})

test('how to update a computer this app cannot update is in the app language', (t) => {
  testLanguage(t, 'zh-Hans')
  assert.equal(updateNeededText.how('linux'), '请在那台电脑上运行 codync-host update。')
  assert.equal(updateNeededText.how('macos'), '请在那台 Mac 上打开 Codync，选择「检查更新」。')
  assert.equal(updateNeededText.how('windows'), '请在那台电脑上更新 Codync。')
  assert.equal(updateNeededText.how('linux', true), 'Codync Cloud 会在它下次休眠前更新它。')
})

test('a computer named like a placeholder keeps its name', (t) => {
  testLanguage(t, 'en-US')
  const behind = { kind: 'updateHost', version: '2.20.0', minimum: '2.26.0' } as const
  // Filling in one pass: the name inserted for {host} is never read as a placeholder itself.
  assert.equal(updateNeededText.detail(behind, '{minimum}', 'macos', false), 'Codync on {minimum} is 2.20.0; that computer needs Codync 2.26.0 or newer.')
  assert.equal(hostVersionLine('2.20.0', null, behind, { kind: 'unavailable' }, '{version}', 'macos').detail[0], '{version} needs Codync 2.26.0 or newer.')
})
