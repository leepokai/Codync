import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot } from './models.ts'
import { hoverTip, loginNameOf, modelPath, rosterTip } from './model-path.ts'

test('a bot with an agent and a model is named agent->model', () => {
  assert.equal(modelPath('codex', 'gpt-5.3-codex', 'Codex'), 'Codex->gpt-5.3-codex')
  assert.equal(modelPath('opencode', 'open-design/deepseek 4.1 flash', 'OpenCode'), 'OpenCode->open-design/deepseek 4.1 flash')
})

test('the agent falls back to its id when the roster has not named it yet', () => {
  assert.equal(modelPath('codex', 'gpt-5.3-codex', null), 'codex->gpt-5.3-codex')
  assert.equal(modelPath('codex', 'gpt-5.3-codex', '  '), 'codex->gpt-5.3-codex')
})

test('a custom command has no model path of its own', () => {
  assert.equal(modelPath('custom', 'anything', 'Custom'), null)
})

test('a bot with no model has no path, so the tip keeps one line', () => {
  assert.equal(modelPath('codex', null, 'Codex'), null)
  assert.equal(modelPath('codex', '', 'Codex'), null)
  assert.equal(modelPath('codex', '   ', 'Codex'), null)
})

test('a model name is trimmed', () => {
  assert.equal(modelPath('codex', '  gpt-5.3-codex  ', 'Codex'), 'Codex->gpt-5.3-codex')
})

test('a login profile the bot picks sits between its agent and its model', () => {
  assert.equal(
    modelPath('opencode', 'opendesign/deepseek-v4.1-flash-eco', 'OpenCode', 'Work'),
    'OpenCode->Work->opendesign/deepseek-v4.1-flash-eco',
  )
  // The computer's own login has no name to add, so blank and absent read the same.
  assert.equal(modelPath('opencode', 'opendesign/hy4-preview', 'OpenCode', '  '), 'OpenCode->opendesign/hy4-preview')
  assert.equal(modelPath('opencode', 'opendesign/hy4-preview', 'OpenCode', null), 'OpenCode->opendesign/hy4-preview')
  // A login name is trimmed like the agent's.
  assert.equal(modelPath('opencode', 'some/model', 'OpenCode', '  Work  '), 'OpenCode->Work->some/model')
})

test('loginNameOf names the profile the computer named, and nothing for the default or an unnamed one', () => {
  const backends = [{ id: 'opencode', loginProfiles: [{ id: 'w', name: 'Work' }, { id: '7b3f', name: null }] }]
  assert.equal(loginNameOf(backends, { backend: 'opencode', loginProfile: 'w' }), 'Work')
  // An unnamed profile's id is a uuid: it would read as noise, so it is left out.
  assert.equal(loginNameOf(backends, { backend: 'opencode', loginProfile: '7b3f' }), null)
  // null (and absent) is the computer's own login, which has no name to add.
  assert.equal(loginNameOf(backends, { backend: 'opencode', loginProfile: null }), null)
  assert.equal(loginNameOf(backends, { backend: 'opencode', loginProfile: '' }), null)
  // An agent hello doesn't know, or one with no login profiles: nothing.
  assert.equal(loginNameOf(backends, { backend: 'mystery', loginProfile: 'w' }), null)
  assert.equal(loginNameOf([{ id: 'grok' }], { backend: 'grok', loginProfile: 'w' }), null)
})

test('blank lines never reach the tip', () => {
  assert.equal(hoverTip(['Bot', '  ']), 'Bot')
  assert.equal(hoverTip([]), '')
})

test('the tip is the heading on one line and the model on the next', () => {
  assert.equal(hoverTip(['Rusty', 'Codex->gpt-5.3-codex']), 'Rusty\nCodex->gpt-5.3-codex')
})

test('a bot without a model keeps a one-line tip — no blank second line', () => {
  assert.equal(hoverTip(['Rusty', null]), 'Rusty')
  assert.equal(hoverTip(['Rusty', undefined]), 'Rusty')
  assert.equal(hoverTip(['Rusty', '']), 'Rusty')
})

test('the computer joins the heading when the roster spans more than one', () => {
  assert.equal(hoverTip(['Rusty · RYANMANOVERKILL', 'Codex->gpt-5.3-codex']), 'Rusty · RYANMANOVERKILL\nCodex->gpt-5.3-codex')
})

test('the roster tip names the bot, then the agent, login and model it answers on', () => {
  const backends = [{ id: 'opencode', loginProfiles: [{ id: 'w', name: 'Work' }] }, { id: 'codex' }]
  const names: Record<string, string> = { opencode: 'OpenCode', codex: 'Codex' }
  const agentName = (id: string) => names[id] ?? id
  const bot = { name: 'Rusty', backend: 'opencode', loginProfile: 'w', model: 'some/model', modelOptions: {} } as unknown as Bot
  assert.equal(rosterTip(bot, 'Rusty', backends, agentName), 'Rusty\nOpenCode->Work->some/model')
  // While a fallback answers, the tip follows its step: agent, login and model, as the row's logo does.
  const onStep = { ...bot, agentStep: { agent: 'codex', loginProfile: null, model: 'gpt-5.3-codex' } } as unknown as Bot
  assert.equal(rosterTip(onStep, 'Rusty', backends, agentName), 'Rusty\nCodex->gpt-5.3-codex')
  // A custom command keeps a one-line tip.
  const custom = { name: 'Cmd', backend: 'custom', model: null } as unknown as Bot
  assert.equal(rosterTip(custom, 'Cmd', backends, agentName), 'Cmd')
})
