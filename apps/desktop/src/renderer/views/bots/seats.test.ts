import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Backend } from '../../../shared/models.ts'
import { loginName, loginSeats, readySeats } from './seats.ts'

const agent = (id: string, rest: Partial<Backend> = {}) => ({ id, name: id.toUpperCase(), available: true, ...rest }) as Backend
const claude = agent('claude', {
  defaultLoginProfile: { name: 'me@home' },
  loginProfiles: [{ id: 'w', name: 'Work Team', signedIn: true }, { id: 'x', name: 'Old', signedIn: false }],
} as Partial<Backend>)
const tr = (t: string) => t

test('each agent is its default login, then its signed-in login profiles', () => {
  const picked: unknown[] = []
  const seats = loginSeats({ backends: [claude, agent('codex')], on: { backend: 'claude', loginProfile: 'w' }, tr, pick: (b, id) => picked.push([b.id, id]) })
  assert.deepEqual(seats.map((s) => [s.key, s.name, s.badge, s.on]), [
    ['claude/', 'CLAUDE · me@home', undefined, false],
    ['claude/w', 'CLAUDE · Work Team', 'WT', true],
    ['codex/', 'CODEX', undefined, false],
  ])
  seats[2]?.pick()
  assert.deepEqual(picked, [['codex', null]])
})

test('the login in use stays even once signed out, and logins can be limited', () => {
  const on = { backend: 'claude', loginProfile: 'x' }
  assert.deepEqual(loginSeats({ backends: [claude], on, tr, pick: () => {} }).map((s) => s.key), ['claude/', 'claude/w', 'claude/x'])
  assert.deepEqual(loginSeats({ backends: [claude], on, tr, pick: () => {}, logins: () => ['w'] }).map((s) => s.key), ['claude/w'])
})

test('a chat or a new thread runs on installed agents and signed-in logins, and on default logins alone on an older host', () => {
  const out = { ...claude, id: 'gemini', name: 'GEMINI', signedIn: false, loginProfiles: undefined } as Backend
  const missing = agent('kiro', { available: false })
  const keys = (on: { backend: string; loginProfile?: string | null }, profiles?: boolean) =>
    readySeats({ backends: [{ ...claude, signedIn: false }, out, missing], on, tr, pick: () => {}, profiles }).map((s) => s.key)
  assert.deepEqual(keys({ backend: 'gemini' }), ['claude/w', 'gemini/'])
  assert.deepEqual(keys({ backend: 'claude', loginProfile: 'x' }), ['claude/w', 'claude/x'])
  assert.deepEqual(keys({ backend: 'kiro' }), ['claude/w'], 'a not-installed agent is not a ready seat, even the one in use')
  assert.deepEqual(keys({ backend: 'claude', loginProfile: 'w' }, false), ['claude/w'])
})

test('an agent without a login has no seat, unless it is the one in use', () => {
  const dirac = agent('dirac', { defaultLogin: false, loginProfiles: [] })
  const keyed = agent('goose', { available: false, defaultLogin: false, loginProfiles: [{ id: 'k', kind: 'apiKey', name: 'Key', signedIn: true }] })
  const keys = (backend: string) => loginSeats({ backends: [claude, dirac, keyed], on: { backend }, tr, pick: () => {} }).map((s) => s.key)
  assert.deepEqual(keys('claude'), ['claude/', 'claude/w', 'goose/k'])
  assert.deepEqual(keys('dirac'), ['claude/', 'claude/w', 'dirac/', 'goose/k'])
  assert.deepEqual(readySeats({ backends: [claude, dirac], on: { backend: 'claude' }, tr, pick: () => {}, profiles: false }).map((s) => s.key), ['claude/'])
})

test('a disabled agent is hidden from the pickers, the one in use included', () => {
  const off = agent('codex', { enabled: false })
  assert.deepEqual(
    loginSeats({ backends: [claude, off], on: { backend: 'claude' }, tr, pick: () => {} }).map((s) => s.key),
    ['claude/', 'claude/w'],
  )
  assert.deepEqual(
    loginSeats({ backends: [off], on: { backend: 'codex' }, tr, pick: () => {} }).map((s) => s.key),
    [],
  )
  // A chat or new thread never starts on a disabled agent.
  assert.deepEqual(
    readySeats({ backends: [claude, off], on: { backend: 'claude', loginProfile: 'w' }, tr, pick: () => {} }).map((s) => s.key),
    ['claude/', 'claude/w'],
  )
  assert.deepEqual(
    readySeats({ backends: [claude, off], on: { backend: 'codex' }, tr, pick: () => {} }).map((s) => s.key),
    ['claude/', 'claude/w'],
  )
  // An older host doesn't say: every agent is offered.
  assert.deepEqual(
    loginSeats({ backends: [agent('codex')], on: { backend: 'claude' }, tr, pick: () => {} }).map((s) => s.key),
    ['codex/'],
  )
})

test('an agent that is not installed says so', () => {
  assert.deepEqual(loginSeats({ backends: [agent('kiro', { available: false })], on: { backend: 'claude' }, tr, pick: () => {} }).map((s) => s.name), ['KIRO (not installed)'])
})

test("an installed agent that can't run says what it lacks, never that it isn't installed", () => {
  const name = (rest: Partial<Backend>) => loginSeats({ backends: [agent('pi', { available: false, ...rest })], on: { backend: 'pi' }, tr, pick: () => {} })[0]?.name
  assert.equal(name({ installed: true, curated: true, node: 'missing' }), 'PI (needs Node.js)')
  assert.equal(name({ installed: true, curated: true, node: null }), "PI (can't run yet)")
  assert.equal(name({ installed: false, curated: true, node: 'missing' }), 'PI (not installed)')
  assert.equal(name({ installed: false, curated: false, node: 'missing' }), 'PI (needs Node.js)', 'Codync adds it by itself, once Node.js is there')
})

test("a seat names its login profile apart, and says on hover why it can't answer", () => {
  const seats = loginSeats({ backends: [claude], on: { backend: 'claude' }, tr, pick: () => {}, note: (l) => (l.loginProfile === 'w' ? 'Usage resets 3:00 PM' : null) })
  assert.deepEqual(seats.map((s) => [s.key, s.login, s.note]), [['claude/', undefined, undefined], ['claude/w', 'Work Team', 'Usage resets 3:00 PM']])
})

test('a line calls a login by its agent, and its login profile or (when asked) the default login', () => {
  const agentName = (id: string) => id.toUpperCase()
  assert.equal(loginName([claude], { backend: 'claude', loginProfile: 'w' }, false, agentName, tr), 'CLAUDE (Work Team)')
  assert.equal(loginName([claude], { backend: 'claude' }, true, agentName, tr), 'CLAUDE (me@home)')
  assert.equal(loginName([claude], { backend: 'claude' }, false, agentName, tr), 'CLAUDE')
  assert.equal(loginName([], { backend: 'codex', loginProfile: 'gone' }, false, agentName, tr), 'CODEX (New login profile)')
})
