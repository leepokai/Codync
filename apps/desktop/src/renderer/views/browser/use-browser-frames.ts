import { useEffect, useState } from 'react'
import type { BrowserFrame, BrowserPicture } from '@shared/models'
import type { BotStore } from '../../store/bot-store'
import { sleep } from '../../store/bot-sync'

/** How long after an answer that didn't come the next one is asked for. */
const RETRY_MS = 1500
/** And after one that says nothing changed. */
const SAME_MS = 250

/** The tab of chat or thread `id` as it is now, while this shows: its last picture stays until the tab has another, or none. */
export function useBrowserFrames(store: BotStore, id: string) {
  const [frame, setFrame] = useState<BrowserFrame | null>(null)
  const [picture, setPicture] = useState<BrowserPicture | null>(null)
  const [lost, setLost] = useState(false)
  useEffect(() => {
    let shown = true
    let after = 0
    let instance: string | undefined
    void (async () => {
      while (shown) {
        try {
          const next = await store.browserFrame(id, after, instance)
          if (!shown) return
          setLost(false)
          setFrame(next)
          if (!next.open) {
            setPicture(null)
            after = 0
            instance = undefined
            await sleep(RETRY_MS)
          }
          else {
            if (next.instance !== instance || next.number !== after) setPicture(next.picture ?? null)
            instance = next.instance
            if (next.number === after) await sleep(SAME_MS)
            after = next.number
          }
        } catch {
          if (!shown) return
          after = 0
          instance = undefined
          setFrame(null)
          setPicture(null)
          setLost(true)
          await sleep(RETRY_MS)
        }
      }
    })()
    return () => { shown = false }
  }, [store, id])
  return { frame, picture, lost }
}
