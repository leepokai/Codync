import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  asksMore, canChange, cloudWarning, folderComputers, foldersChange, hasSandboxSwitch, isOn, parseBotComputers, remoteParent, rowState, rowStatus,
  sandboxChange, shownGrant, switchChange, toggleChange, typedFolder, type ComputerChange, type ComputerRow,
} from './bot-computers.ts'

const tr = (s: string) => s
const row = (change: Partial<ComputerRow> = {}): ComputerRow => ({
  computer: 'vps', computerId: 'c1', online: true, reach: 'ready', allowed: null, pending: null, computerUse: false,
  sandboxSupport: 'full', sandboxGaps: '', os: 'linux', version: '2.66.0', answeredAt: 0, jobs: [], ...change,
})
const files = { files: true, shell: false, screen: false, sandbox: 'on' as const, folders: ['/srv/app'] }

test("botComputers' answer is read defensively: unknown reaches read as away, rows without a name and odd jobs are dropped", () => {
  const view = parseBotComputers({
    inNetwork: true,
    computers: [
      { computer: 'vps', computerId: 'c1', online: true, reach: 'ready', allowed: { files: true, folders: ['/srv/app', 3] }, pending: null,
        computerUse: true, answeredAt: 5, jobs: [{ job: 'j1', command: 'npm run dev', cwd: '/srv/app', running: true, started: 1 }, { command: 'no id' }] },
      { computer: 'desk', reach: 'fromANewerHost', jobs: null },
      { reach: 'ready' },
    ],
  })
  assert.equal(view.inNetwork, true)
  assert.deepEqual(view.computers.map((r) => r.computer), ['vps', 'desk'])
  assert.deepEqual(view.computers[0]!.allowed, { files: true, shell: false, screen: false, sandbox: 'on', folders: ['/srv/app'] }, 'an older computer sandboxes')
  assert.equal(view.computers[0]!.sandboxSupport, null, "an older computer doesn't say whether it can")
  assert.deepEqual(view.computers[0]!.jobs, [{ job: 'j1', command: 'npm run dev', cwd: '/srv/app', running: true, started: 1, exitCode: null }])
  assert.equal(view.computers[1]!.reach, 'away')
  assert.deepEqual(view.computers[1]!.jobs, [])
  assert.deepEqual(parseBotComputers(null), { inNetwork: false, cloud: false, computers: [] }, 'nothing readable: no network, no rows')
})

test('a row is on while it allows something or waits for an Allow, and its toggles show what it waits for', () => {
  assert.equal(isOn(row()), false)
  assert.equal(isOn(row({ allowed: files })), true)
  const asked = { ...files, shell: true }
  assert.equal(isOn(row({ pending: asked })), true, 'asked for, not allowed yet')
  assert.deepEqual(shownGrant(row({ allowed: files, pending: asked })), asked)
})

test("a row's state and status: too old first, then away (since when it last answered), then waiting, then online", () => {
  assert.equal(rowState(row({ reach: 'tooOld', online: true })), 'tooOld')
  assert.equal(rowStatus(row({ reach: 'tooOld' }), tr, 0), 'Codync on vps is too old for this')
  assert.equal(rowState(row({ reach: 'away' })), 'away')
  assert.equal(rowState(row({ online: false })), 'away', 'offline reads as away too')
  assert.equal(rowStatus(row({ reach: 'away' }), tr, 0), 'Away', 'one that never answered says no time')
  assert.match(rowStatus(row({ reach: 'away', answeredAt: Date.now() }), tr, Date.now()), /^Away since \S/)
  assert.equal(rowState(row({ pending: files })), 'waiting')
  assert.equal(rowStatus(row({ pending: files }), tr, 0), 'Online')
  assert.equal(rowState(row()), 'ready')
  assert.deepEqual([row(), row({ pending: files }), row({ reach: 'away' }), row({ reach: 'tooOld' })].map(canChange), [true, true, false, false])
})

test('the switch and toggles send only what moved; the host works out the rest', () => {
  const on = row({ allowed: files })
  assert.deepEqual(switchChange(row(), true, ['/srv/app']), { computer: 'vps', on: true, files: true, folders: ['/srv/app'] }, 'on: Files in the folders picked')
  assert.deepEqual(switchChange(on, false), { computer: 'vps', on: false }, 'off gives up everything there')
  assert.deepEqual(toggleChange(on, 'shell', true), { computer: 'vps', on: true, shell: true }, 'no files key: the host turns Files on with Shell')
  assert.deepEqual(toggleChange(on, 'files', false), { computer: 'vps', on: true, files: false }, 'nor shell: the host lowers it, and revokes when nothing is left')
})

test('the Sandbox switch shows beside Shell on a computer that runs the sandbox, and sends only itself', () => {
  const shell = { ...files, shell: true }
  assert.equal(hasSandboxSwitch(row({ allowed: files })), false, 'only with Shell')
  assert.equal(hasSandboxSwitch(row({ allowed: shell })), true)
  assert.equal(hasSandboxSwitch(row({ allowed: shell, sandboxSupport: 'partial' })), true)
  assert.equal(hasSandboxSwitch(row({ allowed: shell, sandboxSupport: 'unsupported' })), false, 'nothing to turn off')
  assert.equal(hasSandboxSwitch(row({ allowed: shell, sandboxSupport: null })), false, 'an older computer ignores it')
  assert.deepEqual(sandboxChange(row({ allowed: shell }), false), { computer: 'vps', on: true, sandbox: 'off' })
  const parsed = parseBotComputers({ computers: [{ computer: 'vps', allowed: { ...shell, sandbox: 'off' }, sandboxSupport: 'full' }] })
  assert.equal(parsed.computers[0]!.allowed?.sandbox, 'off')
})

test('folders are sent as the whole list: one added once, one taken out', () => {
  const on = row({ allowed: files })
  assert.deepEqual(foldersChange(on, '/srv/tools', true), { computer: 'vps', on: true, folders: ['/srv/app', '/srv/tools'] })
  assert.deepEqual(foldersChange(on, '/srv/app', true), { computer: 'vps', on: true, folders: ['/srv/app'] })
  assert.deepEqual(foldersChange(on, '/srv/app', false), { computer: 'vps', on: true, folders: [] })
  assert.deepEqual(foldersChange(row({ allowed: files, pending: { ...files, folders: ['/a'] } }), '/b', true).folders, ['/a', '/b'], 'from what it waits for')
})

test('a typed folder is a full path on that computer', () => {
  assert.equal(typedFolder('  /srv/app '), '/srv/app')
  assert.equal(typedFolder('~/app'), null, 'that computer takes only a full path')
  assert.equal(typedFolder('C:\\work'), 'C:\\work')
  assert.equal(typedFolder('C:/Users/me/app'), 'C:/Users/me/app')
  assert.equal(typedFolder('srv/app'), null)
  assert.equal(typedFolder('   '), null)
})

test("a new thread's folder may be on a computer that lets the bot read files in some folder there", () => {
  const view = parseBotComputers({ inNetwork: true, computers: [
    { computer: 'vps', allowed: { files: true, folders: ['/srv/app'] } },
    { computer: 'gpu', allowed: { screen: true, folders: ['/data'] } },
    { computer: 'desk', allowed: { files: true, folders: [] } },
    { computer: 'nas' },
  ] })
  assert.deepEqual(folderComputers(view).map((r) => r.computer), ['vps'])
  assert.deepEqual(folderComputers(null), [])
})

test('going up from a folder there stops at the granted folders', () => {
  const roots = ['/srv/app', '/home/me']
  assert.equal(remoteParent('/srv/app/web/src', roots), '/srv/app/web')
  assert.equal(remoteParent('/srv/app/web', roots), '/srv/app')
  assert.equal(remoteParent('/srv/app', roots), null, 'a granted folder goes back to the list')
  assert.equal(remoteParent('/srv/apple/x', roots), null, 'a folder that only starts the same is outside')
  assert.equal(remoteParent('C:\\work\\a', ['C:\\work']), 'C:\\work')
})

test('a cloud computer names its provider in the warning, when the account says who it is', () => {
  assert.match(cloudWarning('box', 'Boat', tr), /^box is a cloud computer at Boat\. Boat could use this access too/)
  assert.match(cloudWarning('box', undefined, tr), /^box is a cloud computer\. Its provider could use this access too/)
  assert.equal(parseBotComputers({ cloud: true }).cloud, true)
})

test('only a change that asks for more is warned about', () => {
  const change = (c: Partial<ComputerChange>) => asksMore({ computer: 'laptop', on: true, ...c })
  assert.ok(change({ files: true }) && change({ shell: true }) && change({ screen: true }) && change({ sandbox: 'off' }))
  assert.ok(!change({ shell: false }) && !change({ sandbox: 'on' }) && !change({ folders: [] }) && !change({ on: false }))
})
