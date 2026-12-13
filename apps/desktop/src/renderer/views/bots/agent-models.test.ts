import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  agentModelsRequest,
  agentModelsScopeKey,
  normalizeLoginProfile,
  resolveAgentModelsCatalogs,
  shouldKeepSharedModels,
} from './agent-models-query.ts'

test('empty, null, and undefined loginProfile normalize to null and omit loginProfile from agentModels request', () => {
  for (const empty of [undefined, null, '']) assert.equal(normalizeLoginProfile(empty), null)
  assert.deepEqual(agentModelsRequest('antigravity', null), { backend: 'antigravity' })
})

test('agentModelsRequest distinguishes each loginProfile for the same backend', () => {
  assert.deepEqual(agentModelsRequest('antigravity', 'pro-7'), {
    backend: 'antigravity',
    loginProfile: 'pro-7',
  })
  assert.deepEqual(agentModelsRequest('antigravity', 'ultra-8'), {
    backend: 'antigravity',
    loginProfile: 'ultra-8',
  })
})

test('a bot-scoped catalog identifies which bot is asking for Turbo permissions', () => {
  assert.deepEqual(agentModelsRequest('antigravity', null, false, 'bot-7'), { backend: 'antigravity', botId: 'bot-7' })
})

test('a refresh asks the computer to read the agent again', () => {
  assert.deepEqual(agentModelsRequest('claude', null, true), { backend: 'claude', refresh: true })
  assert.deepEqual(agentModelsRequest('claude', 'p-1', false), { backend: 'claude', loginProfile: 'p-1' })
})

test('catalog stays on live shared models while modeCatalog adds the matching bot-scoped Turbo to them', () => {
  const shared = { models: [{ id: 'gpt', name: 'GPT', options: [] }], modes: [{ id: 'auto', name: 'Auto' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  const live = { ...shared, models: [{ id: 'gemini', name: 'Gemini', options: [] }] }
  const scopedList = { models: [{ id: 'stale', name: 'Stale', options: [] }], modes: [{ id: 'bypassPermissions', name: 'Turbo' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  const key = agentModelsScopeKey('c1', 'antigravity', null, 'b1')

  // Offline or before scoped loads: shared catalog still powers both models and modes.
  assert.deepEqual(resolveAgentModelsCatalogs(shared, null, key, 'b1'), { catalog: shared, modeCatalog: shared })

  // With a matching scoped response, models and the agent's own modes track live shared updates, with Turbo added.
  const resolved = resolveAgentModelsCatalogs(live, { key, catalog: scopedList }, key, 'b1')
  assert.equal(resolved.catalog, live)
  assert.deepEqual(resolved.modeCatalog?.modes, [{ id: 'auto', name: 'Auto' }, { id: 'bypassPermissions', name: 'Turbo' }])
  const refreshed = { ...live, modes: [{ id: 'auto', name: 'Auto' }, { id: 'plan', name: 'Plan' }] }
  assert.deepEqual(resolveAgentModelsCatalogs(refreshed, { key, catalog: scopedList }, key, 'b1').modeCatalog?.modes?.map((m) => m.id),
    ['auto', 'plan', 'bypassPermissions'], 'a mode the agent newly lists shows without asking for the bot again')

  // If shared has not arrived yet, catalog falls back to the scoped list so models remain selectable.
  assert.deepEqual(resolveAgentModelsCatalogs(null, { key, catalog: scopedList }, key, 'b1'), { catalog: scopedList, modeCatalog: scopedList })
})

test('changing computer, backend, loginProfile, or botId immediately drops stale scoped modes', () => {
  const shared = { models: [{ id: 'gpt', name: 'GPT', options: [] }], modes: [{ id: 'auto', name: 'Auto' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  const scopedList = { models: [{ id: 'scoped', name: 'Scoped', options: [] }], modes: [{ id: 'bypassPermissions', name: 'Turbo' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  const scoped = { key: agentModelsScopeKey('c1', 'antigravity', 'pro-7', 'b1'), catalog: scopedList }

  for (const nextKey of [
    agentModelsScopeKey('c2', 'antigravity', 'pro-7', 'b1'),
    agentModelsScopeKey('c1', 'claude', 'pro-7', 'b1'),
    agentModelsScopeKey('c1', 'antigravity', 'ultra-8', 'b1'),
    agentModelsScopeKey('c1', 'antigravity', 'pro-7', 'b2'),
    agentModelsScopeKey('c1', 'antigravity', 'pro-7', null),
  ]) {
    assert.deepEqual(resolveAgentModelsCatalogs(shared, scoped, nextKey, 'b1'), { catalog: shared, modeCatalog: shared })
  }
  assert.deepEqual(resolveAgentModelsCatalogs(shared, scoped, scoped.key, null), { catalog: shared, modeCatalog: shared })
})

test('shouldKeepSharedModels blocks host Turbo answers from entering the shared cache', () => {
  const withoutTurbo = { models: [], modes: [{ id: 'auto', name: 'Auto' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  const withTurbo = { models: [], modes: [{ id: 'auto', name: 'Auto' }, { id: 'bypassPermissions', name: 'Turbo' }], currentModelId: null, fastMode: false, defaultModelOptions: false }
  assert.equal(shouldKeepSharedModels('antigravity', withoutTurbo), true)
  assert.equal(shouldKeepSharedModels('antigravity', withTurbo), false)
  // Claude's own bypass mode is in its shared list: a bot-scoped answer for it is that list.
  assert.equal(shouldKeepSharedModels('claude', withTurbo), true)
})
