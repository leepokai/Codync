// Mounted inside the running sandbox Electron window by model-picker-provider.spec.ts:
// exercises the real BotSettingsPanel and ModelPicker with OpenCode `<Provider> / <Model>` labels (#734).
import { normalizeBot, type Backend, type BotDraft } from '../src/shared/models'
import { Observable } from '../src/renderer/lib/observable'
import type { AppModel } from '../src/renderer/store/app-model'
import type { BotStore } from '../src/renderer/store/bot-store'
import { AppContext, StoreContext } from '../src/renderer/store/context'
import { BotSettingsPanel } from '../src/renderer/views/bots/BotEditorView'
import type { AgentModels } from '../src/shared/agent-models'
import { mountOverlay } from './overlay'

const MODELS = [
  { id: 'commandcode/gpt-5.4', name: 'CommandCode / GPT-5.4' },
  { id: 'commandcode/gpt-5.3-codex', name: 'CommandCode / GPT-5.3-Codex' },
  { id: 'opencode-go/gpt-5.4', name: 'OpenCode Go / GPT-5.4' },
  { id: 'opencode-go/gpt-5.3-codex', name: 'OpenCode Go / GPT-5.3-Codex' },
  { id: 'opendesign/claude-sonnet-4.6', name: 'OpenDesign Cloud / Claude Sonnet 4.6' },
  { id: 'opendesign/gemini-3.1-pro', name: 'OpenDesign Cloud / Gemini 3.1 Pro' },
  { id: 'synthetic/deepseek-v3.2', name: 'Synthetic / DeepSeek V3.2' },
]

const BACKENDS: Backend[] = [
  {
    id: 'opencode',
    name: 'OpenCode',
    available: true,
    installed: true,
    description: '',
    installHint: '',
    signedIn: true,
    canInstall: false,
    command: '',
    registry: 'opencode',
    curated: true,
  },
]

class FakeStore extends Observable {
  readonly computer = { id: 'e2e-computer', name: 'E2E PC' }
  readonly connection = { kind: 'online' as const }
  readonly hostName = 'E2E PC'
  readonly icons = {}
  readonly screen = null
  private readonly modelLists = new Map<string, AgentModels>()
  readonly bots = new Map([
    [
      'bot-1',
      normalizeBot({
        id: 'bot-1',
        name: 'OpenCode Bot',
        backend: 'opencode',
        loginProfile: null,
        model: 'synthetic/deepseek-v3.2',
        modelOptions: {},
        fallbacks: [],
        selfFallbacks: true,
        threadFallbacks: null,
        maxThreads: null,
        threadWorktrees: null,
        compaction: null,
        manageTeam: null,
      }),
    ],
  ])
  readonly hello = { backends: BACKENDS, home: '' }

  readonly client = {
    call: async (method: string) => {
      if (method === 'connectors' || method === 'skills') return { items: [] }
      if (method === 'agentModels') {
        return {
          models: MODELS.map((m) => ({ options: [], ...m })),
          currentModelId: 'synthetic/deepseek-v3.2',
          fastMode: false,
          defaultModelOptions: true,
          modes: [],
        }
      }
      return {}
    },
  }

  modelsFor(backend: string, loginProfile: string | null) {
    return this.modelLists.get(`${backend}/${loginProfile ?? ''}`) ?? null
  }

  keepModels(backend: string, loginProfile: string | null, list: AgentModels) {
    this.modelLists.set(`${backend}/${loginProfile ?? ''}`, list)
    this.changed()
  }

  backendName(id: string) {
    return BACKENDS.find((b) => b.id === id)?.name ?? id
  }

  agentRegistry(id: string) {
    return BACKENDS.find((b) => b.id === id)?.registry ?? id
  }

  readonly saves: BotDraft[] = []

  async save(draft: BotDraft) {
    this.saves.push(draft)
  }
  async switchBack(_botId: string) {}
}

class FakeApp extends Observable {
  readonly local = {}
  readonly host = { dev: true }
}

export function mount() {
  const store = new FakeStore()
  const unmount = mountOverlay(
    'e2e-model-picker-provider',
    <AppContext.Provider value={new FakeApp() as unknown as AppModel}>
      <StoreContext.Provider value={store as unknown as BotStore}>
        <BotSettingsPanel botId="bot-1" />
      </StoreContext.Provider>
    </AppContext.Provider>,
    'z-index:250;flex-direction:column;width:360px;overflow:auto;padding:16px;',
  )
  return {
    unmount,
    savedModel: () => store.saves.at(-1)?.model ?? null,
  }
}
