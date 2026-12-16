import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  effortLevel,
  effortSelection,
  formatRunningModel,
  modelChoices,
  splitModelLabel,
  type AgentModels,
  type ModelOption,
} from './agent-models.ts'

const levels = (ids: string[]) => ids.map((id) => ({ id, name: id.toUpperCase() }))
const identity = (s: string) => s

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

test('splitModelLabel separates provider prefixes from model names only on space-padded slashes', () => {
  assert.deepEqual(splitModelLabel('CommandCode / GPT-5.4'), { name: 'GPT-5.4', provider: 'CommandCode' })
  assert.deepEqual(splitModelLabel('OpenDesign Cloud / Claude Sonnet 4.6'), {
    name: 'Claude Sonnet 4.6',
    provider: 'OpenDesign Cloud',
  })
  assert.deepEqual(splitModelLabel('OpenRouter / Anthropic / Claude Sonnet 4.6'), {
    name: 'Claude Sonnet 4.6',
    provider: 'OpenRouter / Anthropic',
  })
  assert.deepEqual(splitModelLabel('OpenRouter / openai/gpt-4.1'), {
    name: 'openai/gpt-4.1',
    provider: 'OpenRouter',
  })
  assert.deepEqual(splitModelLabel('Claude Sonnet 4.6'), { name: 'Claude Sonnet 4.6', provider: null })
  assert.deepEqual(splitModelLabel('Default (recommended)'), { name: 'Default (recommended)', provider: null })
  assert.deepEqual(splitModelLabel('synthetic/deepseek-v3.2'), { name: 'synthetic/deepseek-v3.2', provider: null })
  assert.deepEqual(splitModelLabel(' / foo'), { name: ' / foo', provider: null })
  assert.deepEqual(splitModelLabel('foo / '), { name: 'foo / ', provider: null })
  assert.deepEqual(splitModelLabel('   /   '), { name: '   /   ', provider: null })
})

test('modelChoices separates provider prefixes while keeping full searchable labels and current defaults', () => {
  const catalog: AgentModels = {
    currentModelId: 'synthetic/deepseek-v3.2',
    models: [
      { id: 'commandcode/gpt-5.4', name: 'CommandCode / GPT-5.4' },
      { id: 'commandcode/gpt-5.3-codex', name: 'CommandCode / GPT-5.3-Codex' },
      { id: 'opencode-go/gpt-5.4', name: 'OpenCode Go / GPT-5.4' },
      { id: 'opencode-go/gpt-5.3-codex', name: 'OpenCode Go / GPT-5.3-Codex' },
      { id: 'opendesign/claude-sonnet-4.6', name: 'OpenDesign Cloud / Claude Sonnet 4.6' },
      { id: 'opendesign/gemini-3.1-pro', name: 'OpenDesign Cloud / Gemini 3.1 Pro' },
      { id: 'synthetic/deepseek-v3.2', name: 'Synthetic / DeepSeek V3.2' },
    ],
  }
  const { value, options } = modelChoices(catalog, 'synthetic/deepseek-v3.2', identity)
  assert.equal(value, 'synthetic/deepseek-v3.2')
  assert.deepEqual(options[0], {
    id: '',
    label: 'Default · Synthetic / DeepSeek V3.2',
    name: 'Default · DeepSeek V3.2',
    provider: 'Synthetic',
  })
  assert.deepEqual(options.slice(1, 3), [
    { id: 'commandcode/gpt-5.4', label: 'CommandCode / GPT-5.4', name: 'GPT-5.4', provider: 'CommandCode' },
    { id: 'commandcode/gpt-5.3-codex', label: 'CommandCode / GPT-5.3-Codex', name: 'GPT-5.3-Codex', provider: 'CommandCode' },
  ])
  assert.notEqual(options[1].name, options[2].name)

  // Unknown saved model IDs still fall back cleanly without dropping the selection.
  const custom = modelChoices(catalog, 'custom/my-model', identity)
  assert.deepEqual(custom.options.at(-1), { id: 'custom/my-model', label: 'custom/my-model', name: 'custom/my-model', provider: null })
})

test('modelChoices keeps plain models unsplit and formatRunningModel leads with model name', () => {
  const plain: AgentModels = {
    currentModelId: 'opus',
    models: [
      { id: 'default', name: 'Default (recommended)' },
      { id: 'opus', name: 'Opus' },
    ],
  }
  const { options } = modelChoices(plain, 'opus', identity)
  assert.deepEqual(options, [
    { id: '', label: 'Default (recommended)', name: 'Default (recommended)', provider: null },
    { id: 'opus', label: 'Opus', name: 'Opus', provider: null },
  ])
  assert.equal(formatRunningModel({ name: 'Opus', provider: null }, 'High'), 'Opus · High')
  assert.equal(formatRunningModel({ name: 'Opus', provider: null }, null), 'Opus')
  assert.equal(formatRunningModel({ name: 'DeepSeek V3.2', provider: 'Synthetic' }, null), 'DeepSeek V3.2 · Synthetic')
  assert.equal(formatRunningModel({ name: 'GPT-5.4', provider: 'CommandCode' }, 'High'), 'GPT-5.4 · High · CommandCode')
})
