import { useEffect, useState } from 'react'
import type { BrowserFrame, BrowserPicture } from '@shared/models'
import type { BotStore } from '../../store/bot-store'

/** How long after an answer that didn't come the next one is asked for. */
const RETRY_MS = 1500

/** The tab of chat or thread `id` as it is now, while this shows: its last picture stays until the next comes. */
export function useBrowserFrames(store: BotStore, id: string) {
  const [frame, setFrame] = useState<BrowserFrame | null>(null)
  const [picture, setPicture] = useState<BrowserPicture | null>(null)
  const [lost, setLost] = useState(false)
  useEffect(() => {
    let shown = true
    let after = 0
    void (async () => {
      while (shown) {
        try {
          const next = await store.browserFrame(id, after)
          if (!shown) return
          setLost(false)
          setFrame(next)
          if (!next.open) await rest()
          else {
            after = next.number
            if (next.picture) setPicture(next.picture)
          }
        } catch {
          if (shown) setLost(true)
          await rest()
        }
      }
    })()
    return () => { shown = false }
  }, [store, id])
  return { frame, picture, lost }
}

const rest = () => new Promise((resolve) => setTimeout(resolve, RETRY_MS))
