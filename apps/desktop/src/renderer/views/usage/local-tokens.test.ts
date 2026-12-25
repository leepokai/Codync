import assert from 'node:assert/strict'
import test from 'node:test'
import type { LocalTokens } from '@shared/models'
import { agentOptions, filterRows, formatCost, formatTokens, modelOptions } from './local-tokens.ts'

const sample: LocalTokens = {
  agents: [
    { id: 'codex', name: 'Codex', enabled: true, status: 'ok' },
    { id: 'pi', name: 'Pi', enabled: true, status: 'ok' },
    { id: 'claude', name: 'Claude Code', enabled: false, status: 'disabled' },
  ],
  summary: { input: 100, cachedInput: 10, output: 20, total: 130, requests: 2, sessions: 1, cost: null },
  rows: [
    { agent: 'codex', agentName: 'Codex', provider: 'openai', model: 'gpt-5.4', input: 100, cachedInput: 10, output: 20, total: 130, requests: 2, sessions: 1 },
    { agent: 'pi', agentName: 'Pi', provider: 'magpie', model: 'group/model-a', input: null, cachedInput: null, output: null, total: null, requests: null, sessions: 1, cost: 0.02, currency: 'USD' },
  ],
  filter: { range: '7d' },
  updatedAt: 1,
}

test('unknown token fields are not shown as zero', () => {
  assert.equal(formatTokens(undefined), '—')
  assert.equal(formatTokens(null), '—')
  assert.equal(formatTokens(0), '0')
  assert.equal(formatTokens(1500), '1500')
  assert.equal(formatTokens(2_500_000), '2.50M')
  assert.equal(formatCost(sample.summary), null)
  assert.equal(formatCost(sample.rows[1]), '0.0200')
})

test('filters rows by agent and model and lists options', () => {
  assert.equal(filterRows(sample).length, 2)
  assert.deepEqual(filterRows({ ...sample, filter: { ...sample.filter, agent: 'pi' } }).map((r) => r.agent), ['pi'])
  assert.deepEqual(filterRows({ ...sample, filter: { ...sample.filter, model: 'gpt-5.4' } }).map((r) => r.model), ['gpt-5.4'])
  assert.deepEqual(modelOptions(sample).map((o) => o.id), ['', 'gpt-5.4', 'group/model-a'])
  assert.deepEqual(agentOptions(sample).map((o) => o.id), ['', 'codex', 'pi'])
})
