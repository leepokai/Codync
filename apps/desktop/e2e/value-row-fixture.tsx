// Loaded into the running window by e2e/value-row.spec.ts (through the dev server): label and value rows with the long
// path, host name and address a sandbox doesn't have.
import { CardSection, ValueRow } from '../src/renderer/components/Controls'
import type { Bot } from '../src/shared/models'
import { Observable } from '../src/renderer/lib/observable'
import type { BotStore } from '../src/renderer/store/bot-store'
import { StoreContext } from '../src/renderer/store/context'
import { AgentSource } from '../src/renderer/views/marketplace/AgentSource'
import { HomeFolderRow } from '../src/renderer/views/bots/ProjectsRows'
import { mountOverlay } from './overlay'

export const PATH = '/Users/someone_with_a_long_name/.local/share/version-manager/installs/claude/latest/bin/claude'

class FakeStore extends Observable {
  hostName = 'build_server_with_a_name_that_has_nowhere_to_break.internal.example.com'
  connection = { kind: 'online' }
  client = {
    call: () => Promise.resolve({
      runs: 'cli',
      cli: { path: PATH, version: '2.1.337', addedBy: 'computer' },
      build: { id: 'claude-agent-acp', version: '0.92.0', launch: 'npx', downloaded: true },
    }),
  }
}

export function mount(width: number) {
  return mountOverlay('e2e-value-row', (
    <StoreContext.Provider value={new FakeStore() as unknown as BotStore}>
      <div style={{ width }}>
        <AgentSource backendId="claude" installed />
        <CardSection title="Setup">
          <ValueRow label="Address" value={`https://example.com/${'long-path/'.repeat(20)}`} truncate />
          <ValueRow label="Sign-in" detail={Array.from({ length: 8 }, (_, i) => `EXAMPLE_SERVICE_KEY_${i}`).join(', ')} value="Saved keys" />
          <HomeFolderRow bot={{ cwd: PATH.repeat(3) } as Bot} />
        </CardSection>
      </div>
    </StoreContext.Provider>
  ))
}
