import type { AgentModels, ModelOption } from '@shared/agent-models'

// What the demo's two agents offer (`agentModels`), for a bot's model picker and a new thread's.

const effort: ModelOption = {
  id: 'effort', name: 'Effort', kind: 'effort', default: 'medium',
  values: [{ id: 'low', name: 'Low' }, { id: 'medium', name: 'Medium' }, { id: 'high', name: 'High' }],
}

const catalogs: Record<string, AgentModels> = {
  claude: {
    currentModelId: 'default',
    fastMode: false,
    models: [
      { id: 'default', name: 'Default (recommended)', options: [effort] },
      { id: 'opus', name: 'Opus', description: 'For the hardest work', options: [effort] },
      { id: 'sonnet', name: 'Sonnet', description: 'For everyday tasks', options: [effort] },
      { id: 'haiku', name: 'Haiku', description: 'For quick answers' },
    ],
  },
  codex: {
    currentModelId: 'gpt-5-codex',
    fastMode: true,
    models: [
      { id: 'gpt-5-codex', name: 'GPT-5 Codex', options: [effort] },
      { id: 'gpt-5', name: 'GPT-5', options: [effort] },
      { id: 'gpt-5-mini', name: 'GPT-5 mini' },
    ],
  },
}

/** `backend`'s models; an agent the demo doesn't run offers only its default. */
export function demoModels(backend: string): AgentModels {
  return catalogs[backend] ?? { currentModelId: 'default', models: [{ id: 'default', name: 'Default' }] }
}
