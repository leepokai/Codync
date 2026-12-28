import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizeBot, type ProjectSettings } from '../../../shared/models.ts'
import { activeFilter, answerLine, fileName, offerOf, offersFilter, projectFileGroups, serverLines, statusLabel, statusSummary } from './project-settings.ts'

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

const longProject: ProjectSettings = {
  project: '/code/app',
  state: 'on',
  files: [
    { path: 'CLAUDE.md', name: 'CLAUDE.md', agent: 'claude', category: 'instructions', status: 'linked' },
    ...['animate', 'animate-expo', 'write-swift'].map((n) => ({ path: `.claude/skills/${n}`, name: n, agent: 'claude', category: 'skills', status: 'linked' })),
    { path: '.claude/skills/release', name: 'release', agent: 'claude', category: 'skills', status: 'kept' },
    { path: '.mcp.json', name: '.mcp.json', agent: 'claude', category: 'mcp', status: 'linked', error: 'bad JSON' },
    { path: 'AGENTS.md', name: 'AGENTS.md', agent: 'codex', category: 'instructions', status: 'linked' },
    { path: '.codex/config.toml', name: '.codex/config.toml', agent: 'codex', category: 'settings', status: 'untrusted' },
    { path: 'opencode.json', agent: 'opencode', status: 'linked' },
  ],
}

test('files group by agent, then category in a fixed order, with a summary and a problem flag', () => {
  const groups = projectFileGroups(longProject)
  assert.deepEqual(groups.map((g) => [g.id, g.title, g.files.length, g.problem]), [
    ['claude:instructions', 'Instructions', 1, false],
    ['claude:mcp', 'MCP servers', 1, true],
    ['claude:skills', 'Skills', 4, true],
    ['codex:instructions', 'Instructions', 1, false],
    ['codex:settings', 'Settings', 1, true],
    ['opencode:other', 'Files', 1, false],
  ])
  assert.deepEqual(groups[2].summary, [{ phrase: '{count} linked', count: 3 }, { phrase: '{count} not used', count: 1 }])
  assert.deepEqual(groups[4].summary, [{ phrase: '{count} not trusted', count: 1 }])
  // A folded agent sums up all its files, the same way.
  assert.deepEqual(statusSummary(groups.filter((g) => g.agent === 'claude').flatMap((g) => g.files)),
    [{ phrase: '{count} linked', count: 5 }, { phrase: '{count} not used', count: 1 }])
  assert.equal(fileName(groups[2].files[0]), 'animate')
  assert.equal(fileName(groups[5].files[0]), 'opencode.json', 'an older host: the path')
  assert.equal(offersFilter(longProject), true)
  assert.equal(offersFilter({ ...longProject, files: longProject.files.slice(0, 6) }), false)
})

test('the filter keeps the files whose name or path has it, in any case, and the groups left with one', () => {
  assert.deepEqual(projectFileGroups(longProject, 'ANIM').map((g) => [g.id, g.files.map(fileName)]), [['claude:skills', ['animate', 'animate-expo']]])
  assert.deepEqual(projectFileGroups(longProject, '.claude/skills').map((g) => g.files.length), [4])
  assert.deepEqual(projectFileGroups(longProject, 'nothing'), [])
  assert.equal(projectFileGroups(longProject, '  ').length, 6, 'blank: everything')
  assert.equal(activeFilter(longProject, ' anim '), 'anim')
  assert.equal(activeFilter({ ...longProject, files: longProject.files.slice(0, 6) }, 'anim'), '', 'the field gone: no filter')
})
