// Mounted inside the running sandbox window by login-profile-mcp.spec.ts: the real AgentBrings MCP card over a fake
// store that can go offline, which the sandbox's own host never does.
import type { Backend } from '../src/shared/models'
import { Observable } from '../src/renderer/lib/observable'
import type { AppModel } from '../src/renderer/store/app-model'
import type { AgentMcp, BotStore } from '../src/renderer/store/bot-store'
import { AppContext, StoreContext } from '../src/renderer/store/context'
import { AgentBrings } from '../src/renderer/views/marketplace/AgentBrings'
import { mountOverlay } from './overlay'

const profile = (id: string, name: string) => ({ id, kind: 'account' as const, name, label: name, email: null, signedIn: true, vars: [] })

const BACKEND = {
  id: 'claude',
  name: 'Claude Code',
  agentMcp: true,
  signedIn: true,
  loginProfiles: [profile('broken', 'Broken'), profile('work', 'Work')],
} as unknown as Backend

const answer = (name: string): AgentMcp => ({ supported: true, checkedAt: Date.now(), servers: [{ name, group: 'account', state: 'connected', detail: '' }] }) as AgentMcp

class FakeStore extends Observable {
  connection = { kind: 'online' as 'online' | 'offline' }
  private readonly cache = new Map([['work', answer('work-server')]])

  agentGear = async () => ({ skills: [], connectors: [], rules: [], plugins: [] })
  cachedMcp = (_backend: string, login: string) => this.cache.get(login)
  agentMcp = async (_backend: string, login: string) => {
    if (login) throw new Error('read failed')
    const value = answer('default-server')
    this.cache.set(login, value)
    return value
  }

  goOffline() {
    this.connection = { kind: 'offline' }
    this.changed()
  }
}

export function mount() {
  const store = new FakeStore()
  const unmount = mountOverlay(
    'e2e-agent-mcp',
    <AppContext.Provider value={new (class extends Observable {})() as unknown as AppModel}>
      <StoreContext.Provider value={store as unknown as BotStore}>
        <AgentBrings backendId="claude" mcp={BACKEND} />
      </StoreContext.Provider>
    </AppContext.Provider>,
    'z-index:250;flex-direction:column;padding:16px;', // Under the picker's menu, over the window.
  )
  return { unmount, goOffline: () => store.goOffline() }
}
