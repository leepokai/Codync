import { test } from 'node:test'
import assert from 'node:assert/strict'
import { heldLevel, modeChoices, modeIcon, modeWaitsOf } from './agent-mode.ts'
import { withBackend } from './fallbacks.ts'
import type { BotDraft } from './models.ts'

const codex = {
  modes: [
    { id: 'auto', name: 'Auto review', description: 'Only ask for actions detected as potentially unsafe' },
    { id: 'read-only', name: 'Read-only' },
    { id: 'agent-full-access', name: 'Full access' },
  ],
}
const codync = {
  modes: [
    { id: 'ask', name: 'Ask me', description: "You'll get an approval card and a notification whenever the agent asks." },
    { id: 'approveAll', name: 'Approve automatically', description: "Tool requests are approved automatically. Your agent's own settings still apply." },
  ],
}
const labels = (mode: string | null, catalog: { modes: { id: string; name: string }[] } | null) =>
  modeChoices(mode, catalog).choices.map((c) => c.label)

test("the choices are the agent's modes as listed, the bot's mode selected with its description", () => {
  const { choices, selected } = modeChoices('auto', codex)
  assert.deepEqual(choices.map((c) => c.label), ['Auto review', 'Read-only', 'Full access'])
  assert.deepEqual(choices.map((c) => [c.listed, c.codync]), [[true, false], [true, false], [true, false]])
  assert.equal(selected.id, 'auto')
  assert.equal(selected.note, 'Only ask for actions detected as potentially unsafe')
  assert.equal(modeChoices('read-only', codex).selected.label, 'Read-only')
})

test("an agent without modes lists Codync's own, to translate", () => {
  const { choices, selected } = modeChoices('approveAll', codync)
  assert.deepEqual(choices.map((c) => [c.id, c.codync, c.listed]), [['ask', true, true], ['approveAll', true, true]])
  assert.equal(selected.id, 'approveAll')
  // Auto on an agent without it, or no mode, is its default: it asks.
  assert.equal(modeChoices('auto', codync).selected.id, 'ask')
  assert.equal(modeChoices(null, codync).selected.id, 'ask')
  assert.deepEqual(labels('auto', codync), ['Ask me', 'Approve automatically'])
})

test('a bot never shows as more careful than it is', () => {
  // Without a mode it works in the agent's default, and asks: an unlisted Ask me where the list has none.
  const none = modeChoices(null, codex)
  assert.deepEqual([none.selected.label, none.selected.listed, none.selected.codync], ['Ask me', false, true])
  assert.deepEqual(labels(null, codex), ['Auto review', 'Read-only', 'Full access', 'Ask me'])
  // Auto on an agent whose list lacks it, from an older host with no modes listed.
  assert.deepEqual(labels('auto', { modes: [] }), ['Ask me'])
  // An unsupported id neither adds a row nor marks a preset selected.
  const other = modeChoices('bypassPermissions', codex)
  assert.deepEqual([other.selected.label, other.selected.listed, other.selected.codync], ['Not available', false, true])
  const own = modeChoices('approveAll', codex)
  assert.deepEqual([own.selected.label, own.selected.listed, own.selected.codync], ['Approve automatically', false, true])
  assert.deepEqual(other.choices.map((c) => c.id), codex.modes.map((m) => m.id))
})

test('while the list loads only the current mode shows', () => {
  assert.deepEqual(labels('auto', null), ['Auto'])
  assert.deepEqual(labels(null, null), ['Ask me'])
  assert.deepEqual(labels('plan', null), ['plan'])
  assert.equal(modeChoices('plan', null).selected.listed, false)
})

test('a mode the list lacks goes by the agent\'s own name of it while another one waits', () => {
  const codex = { modes: [{ id: 'workspace', name: 'Default' }, { id: 'auto', name: 'Auto review' }] }
  const custom = modeChoices('custom', codex, 'Custom')
  assert.deepEqual([custom.selected.label, custom.selected.codync, custom.choices.length], ['Custom', false, 2])
  assert.equal(modeChoices('workspace', codex, 'Default').selected.listed, true)
  assert.equal(modeChoices('custom', null, 'Custom').selected.label, 'Custom', 'also before the list came')
  assert.equal(modeChoices(null, codex, 'Ask me').selected.codync, true, "Codync's own keeps its name")
})

test('what waits reads as the host sends it, and as nothing from an older host', () => {
  assert.deepEqual(modeWaitsOf({ name: 'Manual', next: 'auto' }), { name: 'Manual', next: 'auto' })
  assert.deepEqual(modeWaitsOf({ name: 'Manual', next: null }), { name: 'Manual', next: null }, "the agent's default")
  assert.deepEqual([modeWaitsOf(null), modeWaitsOf(undefined), modeWaitsOf('x')], [null, null, null])
})

test('each mode has its icon', () => {
  const icon = (id: string, label: string) => modeIcon({ id, label })
  assert.deepEqual(
    [icon('ask', 'Ask me'), icon('approveAll', 'Approve automatically'), icon('plan', 'Plan'), icon('read-only', 'Read-only'),
      icon('acceptEdits', 'Accept edits'), icon('bypassPermissions', 'Bypass permissions'), icon('agent-full-access', 'Full access'),
      icon('bypassPermissions', 'Turbo'), icon('auto', 'Auto')],
    ['hand.raised', 'checkmark.shield', 'list.bullet.clipboard', 'eye', 'pencil', 'exclamationmark.shield', 'exclamationmark.shield',
      'exclamationmark.shield', 'shield'],
  )
})

test('only a level that holds something back has a word: Allow is the normal one', () => {
  assert.deepEqual([heldLevel('auto')?.label, heldLevel('ask')?.label], ['Auto', 'Ask'])
  assert.deepEqual([heldLevel('allow'), heldLevel(null), heldLevel(undefined), heldLevel('a level of a newer host')], [null, null, null, null])
})

test('another agent keeps the picked mode: one that lacks it runs its stand-in, never Auto for it', () => {
  const draft: BotDraft = { name: 'B', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude', cwd: '', mode: 'plan' }
  assert.equal(withBackend(draft, { backend: 'codex' }).mode, 'plan')
  assert.equal(withBackend({ ...draft, mode: 'bypassPermissions' }, { backend: 'codex' }).mode, 'bypassPermissions')
  assert.equal(withBackend({ ...draft, mode: null }, { backend: 'codex' }).mode, null)
})
