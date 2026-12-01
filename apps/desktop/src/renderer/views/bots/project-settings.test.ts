import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizeBot, type ProjectSettings } from '../../../shared/models.ts'
import { answerLine, offerOf, serverLines, statusLabel } from './project-settings.ts'

const botWith = (projectSettings: ProjectSettings | null) =>
  normalizeBot({ id: 'b', backend: 'claude', projects: ['/code/app'], projectSettings })
const settings = (state: ProjectSettings['state'], project = '/code/app'): ProjectSettings => ({ project, state, files: [] })

test("an offer shows its buttons only while the bot is still asked about that project", () => {
  const offer = { text: 'app has its own agent settings', projectSettings: '/code/app' }
  assert.equal(offerOf(offer, botWith(settings('ask'))), 'ask')
  assert.equal(offerOf(offer, botWith(settings('on'))), null, 'answered elsewhere (settings): nothing to press')
  assert.equal(offerOf(offer, botWith(settings('ask', '/code/other'))), null, 'the default project changed since')
  assert.equal(offerOf(offer, botWith(null)), null)
  assert.equal(offerOf(offer, undefined), null)
  assert.equal(offerOf({ text: 'Plain notice' }, botWith(settings('ask'))), null, 'not an offer')
})

test('an answered offer shows its answer, whatever the bot says now', () => {
  const answered = (a: 'on' | 'off') => ({ projectSettings: '/code/app', projectSettingsAnswer: a })
  assert.equal(offerOf(answered('on'), botWith(settings('ask'))), 'on')
  assert.equal(offerOf(answered('off'), botWith(null)), 'off')
  assert.equal(answerLine('on'), "Using the project's agent settings")
  assert.equal(answerLine('off'), "Not using the project's agent settings")
})

test('each status has its label, and only untrusted a fix under it', () => {
  const file = (status: string) => ({ path: 'CLAUDE.md', agent: 'claude', status })
  assert.deepEqual(statusLabel(file('linked')), { label: 'Linked', fix: null })
  assert.deepEqual(statusLabel(file('layered')), { label: "Under the bot's own", fix: null })
  assert.deepEqual(statusLabel(file('kept')), { label: 'Not used: the bot has its own', fix: null })
  assert.equal(statusLabel(file('untrusted')).label, "Codex doesn't trust this project yet")
  assert.match(statusLabel(file('untrusted')).fix ?? '', /trust it; Codync then trusts/)
  assert.deepEqual(statusLabel(file('failed')), { label: "Couldn't link it", fix: null })
  assert.deepEqual(statusLabel(file('copied')), { label: null, fix: null }, 'a newer host: no status, as on the other clients')
})

test(".mcp.json's servers: a renamed one says what it runs as", () => {
  const mcp = { path: '.mcp.json', agent: 'claude', status: 'linked' as const, servers: [{ name: 'db', as: 'db' }, { name: 'memory', as: 'project-memory' }] }
  assert.deepEqual(serverLines(mcp), [{ name: 'db', as: null }, { name: 'memory', as: 'project-memory' }])
  assert.deepEqual(serverLines({ path: 'CLAUDE.md', agent: 'claude', status: 'linked' }), [])
})
