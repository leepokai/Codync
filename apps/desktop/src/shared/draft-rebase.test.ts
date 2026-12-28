import assert from 'node:assert/strict'
import { test } from 'node:test'
import { rebase } from './draft-rebase.ts'
import type { BotDraft } from './models.ts'

test('a settings form takes changes made elsewhere and keeps its own edits', () => {
  const base: BotDraft = { id: 'b', name: 'Lead', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude', cwd: '', mode: 'auto', model: 'sonnet', notify: null }
  const draft = { ...base, notify: false }
  const fresh = { ...base, model: 'opus', name: 'Boss', manageTeam: true }
  assert.deepEqual(rebase(draft, base, fresh), { ...fresh, notify: false })
  // A field edited here stays, even when the host changed it too.
  assert.equal(rebase({ ...draft, model: 'haiku' }, base, fresh).model, 'haiku')
  assert.equal(rebase(draft, base, base), draft, 'nothing moved')
})

test('the echo of a save does not take back an edit undone while it was out', () => {
  const base: BotDraft = { id: 'b', name: 'Lead', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude', cwd: '', mode: 'auto', model: 'sonnet', notify: null }
  const sent = { ...base, projects: ['/p'] }
  const echo = { ...sent, model: 'opus' }
  assert.deepEqual(rebase(base, base, echo, sent), { ...base, model: 'opus' }, 'the undo stays, a change made elsewhere shows')
})
