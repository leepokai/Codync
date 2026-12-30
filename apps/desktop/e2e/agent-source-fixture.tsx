// Loaded into the running window by e2e/agent-source.spec.ts (through the dev server): where an agent comes from, for an
// answer of the host that depends on the CLIs its computer has.
import { Observable } from '../src/renderer/lib/observable'
import type { BotStore } from '../src/renderer/store/bot-store'
import { StoreContext } from '../src/renderer/store/context'
import { AgentSource, type AgentInstall } from '../src/renderer/views/marketplace/AgentSource'
import { mountOverlay } from './overlay'

class FakeStore extends Observable {
  hostName = 'Mac mini'
  connection = { kind: 'online' }
  client = { call: () => Promise.resolve(this.info) }
  constructor(readonly info: AgentInstall) { super() }
}

export function mount(info: AgentInstall) {
  return mountOverlay('e2e-agent-source', (
    <StoreContext.Provider value={new FakeStore(info) as unknown as BotStore}>
      <AgentSource backendId="opencode" installed />
    </StoreContext.Provider>
  ))
}
