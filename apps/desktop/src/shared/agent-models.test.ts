import assert from 'node:assert/strict'
import { test } from 'node:test'
import { effortLevel, effortSelection, findChoices, modelChoices, type AgentModels, type ModelOption } from './agent-models.ts'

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

const tr = (text: string) => text
const grouped: AgentModels = {
  currentModelId: 'or/gpt',
  models: [
    { id: 'auto', name: 'Auto' },
    { id: 'or/gpt', name: 'OpenRouter / GPT-5.4', group: { name: 'OpenRouter', model: 'GPT-5.4', label: 'GPT-5.4 · OpenRouter' } },
    { id: 'or/glm', name: 'OpenRouter / GLM-5', group: { name: 'OpenRouter', model: 'GLM-5', label: 'GLM-5' } },
    { id: 'gpt', name: 'OpenAI / GPT-5.4', group: { name: 'OpenAI', model: 'GPT-5.4', label: 'GPT-5.4 · OpenAI' } },
  ],
}

test("a picker's rows name the model under its provider, and the closed one tells two of a name apart", () => {
  const { options } = modelChoices(grouped, 'gone', tr)
  assert.deepEqual(options.map((o) => [o.id, o.name, o.label, o.provider]), [
    ['', 'Default · GPT-5.4 · OpenRouter', 'Default · GPT-5.4 · OpenRouter', undefined],
    ['gone', 'gone', 'gone', undefined], // a saved model the list lacks, before the first provider
    ['auto', 'Auto', 'Auto', undefined],
    ['or/gpt', 'GPT-5.4', 'GPT-5.4 · OpenRouter', 'OpenRouter'],
    ['or/glm', 'GLM-5', 'GLM-5', 'OpenRouter'],
    ['gpt', 'GPT-5.4', 'GPT-5.4 · OpenAI', 'OpenAI'],
  ])
  assert.deepEqual(findChoices(options, 'openrouter').slice(1).map((o) => o.id), ['or/gpt', 'or/glm'], "a provider's name finds its models")
  assert.deepEqual(findChoices(options, 'glm').map((o) => o.id), ['or/glm'])
})

test('a list without providers is as it was, a saved model it lacks last', () => {
  const { options } = modelChoices({ models: [{ id: 'default', name: 'Default (recommended)' }, { id: 'opus', name: 'Opus' }] }, 'gone', tr)
  assert.deepEqual(options.map((o) => [o.id, o.label, o.provider]), [['', 'Default (recommended)', undefined], ['opus', 'Opus', undefined], ['gone', 'gone', undefined]])
})
