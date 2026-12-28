import { useEffect, useState } from 'react'
import type { Entry } from '@shared/models'
import { Dialog } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'
import type { ThreadRef } from '../../store/bot-store'
import { useStore } from '../../store/context'

/** A message to rewind to, and where its text goes back to. */
export interface RewindTarget {
  entry: Entry
  /** The message box's draft its text goes back to. */
  draftKey: string
  thread?: ThreadRef
}

/**
 * Asks before a rewind: the message and everything after it leave the chat, its text comes back to the message box,
 * and what left the chat stays. When the bot's folder has a version from then, a second button takes it back too.
 */
export function RewindDialog({ target, onClose }: { target: RewindTarget | null; onClose: () => void }) {
  const tr = useTr()
  const store = useStore()
  const [folder, setFolder] = useState(false)
  useEffect(() => {
    setFolder(false)
    if (!target) return
    let current = true
    store.rewindPoint(target.entry, target.thread).then((p) => current && setFolder(p.folder), () => {})
    return () => {
      current = false
    }
  }, [store, target])
  const rewind = (withFolder: boolean) => {
    if (target) void store.rewind(target.entry, { folder: withFolder, thread: target.thread, draftKey: target.draftKey })
  }
  const message = [
    tr('This message and everything after it leave the chat, and its text comes back to your message box.'),
    tr('Messages to other bots, tasks, routines and files made since stay.'),
    ...(folder ? [tr("Rewind with folder also brings the bot's folder back to how it was then.")] : []),
  ].join(' ')
  return (
    <Dialog
      open={target !== null}
      title={tr('Rewind to this message?')}
      message={message}
      actions={[
        ...(folder ? [{ title: 'Rewind with folder', action: () => rewind(true) }] : []),
        { title: 'Rewind', action: () => rewind(false) },
      ]}
      onClose={onClose}
    />
  )
}
