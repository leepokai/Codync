import assert from 'node:assert/strict'
import { test } from 'node:test'
import { effortLevel, effortSelection, type ModelOption } from './agent-models.ts'

const levels = (ids: string[]) => ids.map((id) => ({ id, name: id.toUpperCase() }))

test('the effort shows the chosen level, else the agent’s own, else the middle one', () => {
  const effort: ModelOption = { id: 'effort', name: 'Effort', values: levels(['low', 'medium', 'high']), default: 'medium' }
  assert.equal(effortLevel(effort, 'high'), 2)
  assert.equal(effortLevel(effort, undefined), 1)
  assert.equal(effortLevel(effort, 'xhigh'), 1)
  assert.equal(effortLevel({ ...effort, values: levels(['a', 'b', 'c', 'd', 'e']), default: 'max' }, undefined), 2)
})

test('picking the agent’s own effort removes the override', () => {
  const effort: ModelOption = { id: 'effort', name: 'Effort', values: levels(['low', 'medium', 'high']), default: 'medium' }
  assert.equal(effortSelection(effort, 'low'), 'low')
  assert.equal(effortSelection(effort, 'medium'), undefined)
  assert.equal(effortSelection({ ...effort, default: 'max' }, 'medium'), 'medium')
})
