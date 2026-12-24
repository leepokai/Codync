import type { IslandSummary } from '@shared/island'
import { prefs } from '../lib/prefs'
import { AppModel } from '../store/app-model'
import { islandSummary } from '../views/island-summary'
import { showIsland, type IslandStory } from './bridge'

/** What Claude Code says when the model's servers have too much to do. */
const ERROR = 'API Error: 529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"},"request_id":"req_011C"}'

/**
 * What the notch island shows in its pictures: the story, summed up by the app's own stores as the chat window sums it
 * up, but without that window. `turn-ended` (a bot's status, sent by a screenshot) ends the turn of the first bot at
 * work, with nothing left to approve: the island's notice.
 */
function storyIsland(): IslandStory {
  const app = new AppModel()
  void app.start()
  let ended: string | null = null
  const summary = (): IslandSummary => {
    const now = islandSummary(app)
    const at = now.bots.findIndex((bot) => bot.chat === 'working')
    if (!ended || at < 0) return now
    return { ...now, permissions: [], bots: now.bots.with(at, { ...now.bots[at]!, chat: ended, status: ended, error: ended === 'failed' ? ERROR : null }) }
  }
  const listeners = new Set<(summary: IslandSummary) => void>()
  const tell = () => listeners.forEach((listener) => listener(summary()))
  const followed = new Set<unknown>()
  app.subscribe(() => {
    for (const store of app.stores.values()) {
      if (followed.has(store)) continue
      followed.add(store)
      store.subscribe(tell)
    }
    tell()
  })
  prefs.appLanguage.subscribe(tell)
  addEventListener('turn-ended', (e) => {
    ended = (e as CustomEvent<string>).detail
    tell()
  })
  return {
    summary,
    onSummary(listener) {
      listeners.add(listener)
      return () => void listeners.delete(listener)
    },
  }
}

if (import.meta.env.MODE === 'screenshots' && new URLSearchParams(location.search).get('window') === 'island') showIsland(storyIsland())
