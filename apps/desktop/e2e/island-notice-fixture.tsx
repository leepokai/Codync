// Loaded into the running window by e2e/island-notice.spec.ts (through the dev server): the notch's done and failed
// notices over the window, since a sandbox run keeps the island window off the screen.
import type { IslandBot, IslandSummary } from '../src/shared/island'
import { useModel } from '../src/renderer/lib/observable'
import { IslandModel } from '../src/renderer/views/island/island-model'
import { Notice } from '../src/renderer/views/island/IslandViews'
import { mountOverlay } from './overlay'

const writer = (chat: string, away: boolean): IslandBot => ({
  ref: 'e2e', name: 'Writer', shape: 'blob', color: 'blue', status: chat, chat, away, backend: 'Claude Code', folder: 'e2e',
  detail: 'Old reply in its own chat', steps: [], error: null,
})
const summary = (bot: IslandBot): IslandSummary => ({ bots: [bot], permissions: [], usage: [] })

/** Feeds the island a turn (`away`: outside the bot's own chat) that ends `end`, as the app's summaries would. */
export function mount(away: boolean, end: 'idle' | 'failed') {
  const model = new IslandModel()
  const apply = (s: IslandSummary) => (model as unknown as { apply: (s: IslandSummary) => void }).apply(s)
  apply(summary(writer('working', away)))
  apply(summary(writer(end, false)))
  return mountOverlay('e2e-island-notice island-root', <Island model={model} />)
}

/** Shows the notice as IslandWindow does. */
function Island({ model }: { model: IslandModel }) {
  useModel(model)
  const bot = model.noticeBot
  return bot ? <Notice model={model} bot={bot} failed={model.notice?.kind === 'failed'} away={model.notice?.away ?? false} /> : null
}
