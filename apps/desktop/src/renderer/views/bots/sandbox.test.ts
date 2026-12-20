import assert from 'node:assert/strict'
import { test } from 'node:test'
import { sandboxWhileSaving, type BotSandbox } from '../../../shared/models.ts'
import { appIsolation, holdChoices, networkCaption, networkPicks, typedPort, withFolder, withItem, withoutFolder } from './sandbox.ts'

const sandbox = (change: Partial<BotSandbox> = {}): BotSandbox => ({
  hold: 'off', isolateApps: true, inEffect: 'off', own: { state: 'off' }, unavailable: null, appsUnavailable: null,
  folders: [{ path: '/bots/b', kind: 'own' }, { path: '/code/app', kind: 'project' }, { path: '/code/lib', kind: 'added' }],
  ...change,
})
const open = (s: BotSandbox) => holdChoices(s, 'Claude Code').filter((c) => !c.disabled).map((c) => c.id)
const caption = (s: BotSandbox, id: string) => holdChoices(s, 'Claude Code').find((c) => c.id === id)?.caption.text

test("off and Codync's can be picked; the agent's own shows only for an agent that has one, and is turned on there", () => {
  assert.deepEqual(open(sandbox()), ['off', 'codync'])
  assert.equal(caption(sandbox(), 'agent'), 'Off. Turn it on in {agent} to use it.')
  assert.deepEqual(holdChoices(sandbox({ own: null }), 'goose').map((c) => c.id), ['off', 'codync'])
})

test("while the agent's own is on, nothing else can be picked, and each says what to do first", () => {
  const on = sandbox({ own: { state: 'on', by: 'settings' }, inEffect: 'agent' })
  assert.deepEqual(open(on), ['agent'])
  assert.equal(caption(on, 'codync'), "Turn off {agent}'s own sandbox in its settings first.")
  const byMode = sandbox({ own: { state: 'on', by: 'mode' }, inEffect: 'agent' })
  assert.match(caption(byMode, 'codync') ?? '', /^Change this bot's mode first/)
  assert.match(caption({ ...on, hold: 'codync' }, 'codync') ?? '', /^Used again once/, 'the choice is kept')
})

test("unread agent settings don't close Codync's", () => {
  assert.deepEqual(open(sandbox({ own: { state: 'unknown' } })), ['off', 'codync'])
})

test("where it can't hold the bot, Codync's says why and can't be picked, but one picked before stays", () => {
  const unavailable = { reason: 'computer', text: 'no kernel support' }
  assert.deepEqual(open(sandbox({ unavailable })), ['off'])
  assert.deepEqual(holdChoices(sandbox({ unavailable }), 'x')[1]?.caption.values, { reason: 'no kernel support' })
  assert.deepEqual(open(sandbox({ unavailable, hold: 'codync', inEffect: 'codync' })), ['off', 'codync'])
})

test("the apps' switch is locked on only while Codync's sandbox holds the bot", () => {
  assert.deepEqual([appIsolation(sandbox()).on, appIsolation(sandbox()).locked], [true, false])
  const off = appIsolation(sandbox({ isolateApps: false }))
  assert.equal(off.on, false)
  assert.match(off.caption.text, /Codync's sign-in files/)
  const held = appIsolation(sandbox({ isolateApps: false, hold: 'codync', inEffect: 'codync' }))
  assert.deepEqual([held.on, held.locked], [true, true])
  const agents = appIsolation(sandbox({ isolateApps: false, hold: 'codync', inEffect: 'agent' }))
  assert.deepEqual([agents.on, agents.locked], [false, false], "back to the user's own value")
  assert.match(appIsolation(sandbox({ appsUnavailable: 'no' })).caption.text, /ask before every action/)
})

test('only the folders the user added are sent back, each once', () => {
  assert.deepEqual(withFolder(sandbox(), '/code/new'), ['/code/lib', '/code/new'])
  assert.equal(withFolder(sandbox(), '/code/app'), null)
  assert.deepEqual(withoutFolder(sandbox(), '/code/lib'), [])
})

test('the network picker closes where the computer cannot limit it, unless the bot already is limited', () => {
  assert.equal(networkCaption(sandbox({ network: 'open' })).text, 'It can connect anywhere.')
  assert.match(networkCaption(sandbox({ network: 'allowlist' })).text, /asks you about any other/)
  const cant = sandbox({ network: 'open', networkUnavailable: 'no namespaces' })
  assert.deepEqual(networkCaption(cant).values, { reason: 'no namespaces' })
  assert.deepEqual([networkPicks(sandbox()), networkPicks(cant), networkPicks({ ...cant, network: 'modelOnly' })], [true, false, true])
})

test('a domain or a port joins its list once, and only a port the host takes', () => {
  assert.deepEqual(withItem(['a.com'], 'b.com'), ['a.com', 'b.com'])
  assert.equal(withItem(['a.com'], 'a.com'), null)
  assert.deepEqual(['11434', ' 3000 ', '80', '70000', '12ab', ''].map(typedPort), [11434, 3000, null, null, null, null])
})

test('a folder taken out goes at once, so taking out a second before the host answers leaves the first out', () => {
  const two = sandbox({ folders: [...sandbox().folders, { path: '/code/api', kind: 'added' }] })
  const first = sandboxWhileSaving(two, { writable: withoutFolder(two, '/code/lib') })
  assert.deepEqual(withoutFolder(first, '/code/api'), [], 'the second change no longer names the first folder')
  assert.deepEqual(first.folders.map((f) => f.kind), ['own', 'project', 'added'])
  const adding = sandboxWhileSaving(two, { writable: withFolder(two, '/code/new') ?? [] })
  assert.deepEqual(adding.folders, two.folders, 'one added shows once the host has checked it')
  const limited = sandboxWhileSaving(sandbox({ network: 'allowlist', domains: ['a.com', 'b.com'] }), { domains: ['a.com', 'c com'] })
  assert.deepEqual(limited.domains, ['a.com'], 'nor does a domain the host may refuse show before it is checked')
  const held = sandboxWhileSaving(sandbox(), { hold: 'codync' })
  assert.deepEqual([held.hold, held.inEffect], ['codync', 'codync'])
  assert.equal(sandboxWhileSaving(sandbox({ inEffect: 'agent' }), { hold: 'codync' }).inEffect, 'agent')
})
