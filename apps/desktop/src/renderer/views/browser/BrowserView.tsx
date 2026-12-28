import { useEffect, useRef, useState } from 'react'
import type { BrowserFrame, BrowserInput } from '@shared/models'
import { fill } from '@shared/fill'
import { Button, IconButton, Spinner } from '../../components/Controls'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { EntryForm, TextArea, TextInput } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { useBrowserFrames } from './use-browser-frames'
import { useBrowserInput, useBrowserSend } from './use-browser-input'
import './browser-view.css'

/**
 * A bot's own browser in a sheet over the window: the tab of chat or thread `id` as the bot works in it, and the mouse
 * and keyboard over it once the user takes over. Closing the sheet gives it back.
 */
export function BrowserView({ id, name }: { id: string; name: string }) {
  const tr = useTr()
  const store = useStore()
  useScreenViewed('own_browser')
  const { frame, picture, lost } = useBrowserFrames(store, id)
  const { send, error } = useBrowserSend(store, id)
  // The event tells of a change before the next picture does.
  const control = store.openBrowser(id)?.control ?? (frame?.open ? frame.control : 'bot')
  const mine = control === 'user' && frame?.open === true
  const stage = useRef<HTMLDivElement>(null)
  const keys = useRef<HTMLTextAreaElement>(null)
  useBrowserInput({ stage, keys, picture, enabled: mine, send })
  const has = useRef(mine)
  has.current = mine
  useEffect(() => () => {
    if (has.current) void store.controlBrowser(id, false)
  }, [store, id])
  const open = frame?.open ? frame : null
  const note = error ?? (lost ? 'The connection to the browser was lost. Trying again…' : null)
  return (
    <SheetPage className="browser-view">
      <ModalHeader
        icon="globe"
        title={tr('Browser')}
        subtitle={frame?.open === false ? undefined : mine ? fill(tr('You have it. {name} waits until you hand it back.'), { name }) : fill(tr('{name} is using it. Take over to click and type.'), { name })}
        trailing={open ? (
          <>
            <Button kind={mine ? 'primary' : 'secondary'} onClick={() => void store.controlBrowser(id, !mine)}>{mine ? 'Hand back' : 'Take over'}</Button>
            <IconButton title="Close the browser" icon="power" onClick={() => store.stopBrowser(id)} />
          </>
        ) : null}
      />
      <BrowserBar url={open?.url ?? ''} mine={mine} send={send} />
      <div ref={stage} className="browser-view-stage">
        {open && picture ? <img className="browser-view-picture" src={`data:image/jpeg;base64,${picture.jpeg}`} alt={tr('The page in the browser')} draggable={false} /> : null}
        <TextArea ref={keys} className="browser-view-keys" aria-label={tr('Keyboard for the browser')} autoComplete="off" autoCorrect="off" spellCheck={false} tabIndex={-1} data-captures-keys={mine ? '' : undefined} />
        {!frame || (open && !picture && !open.dialog) ? <Spinner size={18} /> : null}
        {frame && !open ? <Text size="body" tone="secondary">{tr('The browser is closed.')}</Text> : null}
        {open?.dialog ? <PageQuestion key={open.dialog.text} dialog={open.dialog} mine={mine} send={send} /> : null}
      </div>
      {note ? <Text as="div" size="caption" tone="danger" role="alert" className="browser-view-note">{tr(note)}</Text> : null}
    </SheetPage>
  )
}

/** Where the tab is; an address to type and the ways around while the user has it. */
function BrowserBar({ url, mine, send }: { url: string; mine: boolean; send: (input: BrowserInput) => void }) {
  const tr = useTr()
  /** What the user types; null while the bar follows the page. */
  const [typed, setTyped] = useState<string | null>(null)
  const go = () => {
    if (typed?.trim()) send({ type: 'go', url: typed })
    setTyped(null)
  }
  return (
    <HStack gap={4} className="browser-view-bar">
      <IconButton title="Back" icon="chevron.left" size={26} disabled={!mine} onClick={() => send({ type: 'back' })} />
      <IconButton title="Forward" icon="chevron.right" size={26} disabled={!mine} onClick={() => send({ type: 'forward' })} />
      <IconButton title="Refresh" icon="arrow.clockwise" size={26} disabled={!mine} onClick={() => send({ type: 'reload' })} />
      <EntryForm className="browser-view-form" onSubmit={(e) => { e.preventDefault(); go() }}>
        <TextInput className="browser-view-address selectable" value={typed ?? url} readOnly={!mine} onChange={(e) => setTyped(e.target.value)} onBlur={() => setTyped(null)} placeholder={tr('Web address')} aria-label={tr('Web address')} spellCheck={false} autoCapitalize="off" />
      </EntryForm>
    </HStack>
  )
}

/** A question the page put over itself (`confirm`, `prompt`…), which its picture doesn't show. */
function PageQuestion({ dialog, mine, send }: { dialog: NonNullable<Extract<BrowserFrame, { open: true }>['dialog']>; mine: boolean; send: (input: BrowserInput) => void }) {
  const tr = useTr()
  const [answer, setAnswer] = useState('')
  const reply = (accept: boolean) => send({ type: 'dialog', accept, ...(dialog.kind === 'prompt' ? { text: answer } : {}) })
  return (
    <VStack gap={12} className="browser-view-question">
      <Text size="caption" tone="secondary">{tr('The page asks')}</Text>
      <Text size="body" tone="text" className="selectable">{dialog.text}</Text>
      {dialog.kind === 'prompt' ? <TextInput className="browser-view-address" value={answer} readOnly={!mine} onChange={(e) => setAnswer(e.target.value)} aria-label={tr('Answer')} /> : null}
      <HStack gap={8} justify="flex-end">
        {dialog.kind === 'alert' ? null : <Button kind="secondary" disabled={!mine} onClick={() => reply(false)}>Cancel</Button>}
        <Button disabled={!mine} onClick={() => reply(true)}>OK</Button>
      </HStack>
    </VStack>
  )
}
