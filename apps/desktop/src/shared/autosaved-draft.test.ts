import assert from 'node:assert/strict'
import { test } from 'node:test'
import { AutosavedDraft } from './autosaved-draft.ts'
import type { BotDraft } from './models.ts'

const bot: BotDraft = { id: 'b', name: 'Lead', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude', cwd: '', mode: 'auto', model: 'sonnet', notify: null }

test('a setting changed back while its save is out stays, and is sent once that save lands', () => {
  let undos = 0
  const form = new AutosavedDraft(bot, () => { undos++ })
  form.draft = { ...bot, notify: true }
  assert.deepEqual(form.send(bot), { ...bot, notify: true })
  form.draft = { ...form.draft, notify: null }
  form.follow({ ...bot, notify: true })
  assert.equal(form.draft.notify, null, 'the echo, before the answer')
  form.landed({ ...bot, notify: true })
  assert.equal(form.draft.notify, null, 'the answer')
  assert.deepEqual(form.send({ ...bot, notify: true }), bot)
  form.landed(bot)
  assert.equal(form.send(bot), null, 'nothing left to save')
  assert.equal(undos, 1, 'the echo and the answer report one preserved undo')
})

test('a change made elsewhere while a save is out shows, and is not saved over', () => {
  const form = new AutosavedDraft(bot)
  form.draft = { ...bot, notify: true }
  form.send(bot)
  form.follow({ ...bot, model: 'opus' })
  form.landed({ ...bot, model: 'opus', notify: true })
  assert.deepEqual(form.draft, { ...bot, model: 'opus', notify: true })
  assert.equal(form.send(form.draft), null)
  form.follow({ ...bot, model: 'opus', notify: false })
  assert.equal(form.draft.notify, false, 'a field whose save landed follows the host again')
})

test('a refused save leaves the edit in the form, and undoing it sends nothing', () => {
  const form = new AutosavedDraft(bot)
  form.draft = { ...bot, notify: true }
  form.send(bot)
  form.landed(null)
  assert.equal(form.draft.notify, true)
  form.draft = { ...form.draft, notify: null }
  assert.equal(form.send(bot), null)
})

test('a form that opened before the bot changed sends nothing by itself', () => {
  const form = new AutosavedDraft(bot)
  assert.equal(form.send({ ...bot, backend: 'codex' }), null)
  assert.equal(form.draft.backend, 'codex')
})
