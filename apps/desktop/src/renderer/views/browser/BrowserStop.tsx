import { useState } from 'react'
import { IconButton } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { useStore } from '../../store/context'

export function conversation(store: BotStore, id: string) {
  const chat = store.bots.get(id)
  if (chat) return chat.name
  for (const bot of store.bots.values()) {
    const task = bot.work.find((item) => item.thread === id)
    if (task) return bot.plain ? task.title : [bot.name, task.title].join(' · ')
  }
  return null
}

export function BrowserStop({ id }: { id: string }) {
  const store = useStore()
  const tr = useTr()
  const [preview, setPreview] = useState<{ names: string; instances?: Record<string, string> }>()
  const current = store.openBrowser(id)
  if (!current) return null
  function prepare() {
    if (!current) return
    const rows = current.ownerId ? store.browser?.open?.filter((row) => row.ownerId === current.ownerId) ?? [] : [current]
    const names = rows.map((row) => conversation(store, row.botId) ?? tr('Thread')).join(' · ')
    const instances = current.instance ? Object.fromEntries(rows.map((row) => [row.botId, row.instance ?? ''])) : undefined
    setPreview({ names, instances })
  }
  return <>
    <IconButton title="Close the browser" icon="power" disabled={store.isOffline} onClick={prepare} />
    <Dialog open={!!preview} title={tr('Close all tabs?')} message={preview?.names ?? ''}
      actions={[{ title: 'Close all tabs', destructive: true, action: () => { if (preview) store.stopBrowser(id, preview.instances) } }]}
      onClose={() => setPreview(undefined)} />
  </>
}
