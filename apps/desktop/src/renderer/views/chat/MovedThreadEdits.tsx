import { useLayoutEffect, useRef, useState } from 'react'
import type { Attachment, Entry } from '@shared/models'
import { CardForm, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import type { BotStore, ThreadRef } from '../../store/bot-store'
import { useStore } from '../../store/context'

type Recovery = NonNullable<ReturnType<BotStore['openMovedThreadEdits']>>

export function MovedThreadEdits({ thread, threadId }: { thread: ThreadRef; threadId: string }) {
  const store = useStore()
  const tr = useTr()
  const opening = useRef(0)
  const [review, setReview] = useState<{ store: BotStore; recovery: Recovery; controller: AbortController; id: number }>()
  const entries = review?.store === store && !review.controller.signal.aborted ? review.recovery.entries() : []
  const active = entries.length ? review : undefined
  useLayoutEffect(() => () => active?.controller.abort(), [active])
  const close = () => {
    review?.controller.abort()
    setReview(undefined)
  }
  return (
    <>
      {entries.length || store.movedThreadEdits(thread, threadId).length ? (
        <HStack justify="center">
          <button className="thread-option" onClick={() => {
            const recovery = store.openMovedThreadEdits(thread, threadId)
            if (recovery) setReview({ store, recovery, controller: new AbortController(), id: ++opening.current })
          }}>
            <Icon name="doc.text" size={14} />
            <Text size="footnote" tone="secondary">{tr('Draft kept')}</Text>
          </button>
        </HStack>
      ) : null}
      <Sheet open={!!active} onClose={close} width={460}>
        {active ? <SavedEdits key={active.id} entries={entries} recovery={active.recovery} signal={active.controller.signal} /> : null}
      </Sheet>
    </>
  )
}

function SavedEdits({ entries, recovery, signal }: { entries: Entry[]; recovery: Recovery; signal: AbortSignal }) {
  const tr = useTr()
  const [deleting, setDeleting] = useState<Entry>()
  const chosen = deleting && entries.includes(deleting) ? deleting : undefined
  return (
    <SheetPage>
      <ModalHeader title={tr('Draft kept')} />
      <CardForm>
        {entries.map((entry) => (
          <VStack key={entry.id} gap={6}>
            {entry.data.text ? <Text as="div" className="selectable work-thread-told-text">{entry.data.text}</Text> : null}
            {entry.data.attachments?.map((file, index) => (
              <SavedEditFile key={`${file.id}/${index}`} file={file} save={() => recovery.saveFile(entry, file.id, signal)} signal={signal} />
            ))}
            <HStack justify="flex-end"><IconButton title="Delete" icon="trash" onClick={() => setDeleting(entry)} /></HStack>
          </VStack>
        ))}
      </CardForm>
      <Dialog open={!!chosen} title={tr('Discard the draft and its attachments?')} onClose={() => setDeleting(undefined)}
        actions={chosen ? [{ title: 'Delete', destructive: true, action: () => { if (!signal.aborted) recovery.discard(chosen) } }] : []} />
    </SheetPage>
  )
}

function SavedEditFile({ file, save, signal }: { file: Attachment; save: () => ReturnType<Recovery['saveFile']>; signal: AbortSignal }) {
  const tr = useTr()
  const [state, setState] = useState<'saving' | 'unavailable' | 'failed'>()
  const exportFile = async () => {
    if (signal.aborted) return
    setState('saving')
    const outcome = await save()
    if (!signal.aborted) setState(outcome === 'unavailable' || outcome === 'failed' ? outcome : undefined)
  }
  return (
    <VStack gap={2}>
      <HStack gap={4}>
        <IconButton title={`${tr('Save')} — ${file.name}`} icon="arrow.down.to.line" disabled={state === 'saving'} onClick={() => void exportFile()} />
        <Text size="footnote" tone="secondary" truncate title={file.name}>{file.name}</Text>
      </HStack>
      {state ? (
        <Text role="status" tone={state === 'saving' ? 'secondary' : 'danger'} size="footnote">
          {tr(state === 'saving' ? 'Saving…' : state === 'unavailable' ? "Couldn't read this file" : 'Failed')}
        </Text>
      ) : null}
    </VStack>
  )
}
