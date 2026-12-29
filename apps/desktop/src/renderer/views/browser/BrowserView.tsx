import { useEffect, useRef, useState } from 'react'
import type { BrowserDialog, BrowserInput } from '@shared/models'
import { Button, IconButton, Spinner } from '../../components/Controls'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { EntryForm, TextArea, TextInput } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { browserControlNote } from '../../lib/browser-state'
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
export function BrowserView({ id, name, watching = false }: { id: string; name: string; watching?: boolean }) {
  const tr = useTr()
  const store = useStore()
  useScreenViewed('own_browser')
  const { frame, picture, lost } = useBrowserFrames(store, id)
  const open = frame?.open ? frame : null
  // Only a reply to this viewer can confirm ownership. The broadcast is shared by all devices.
  const control = open?.control ?? 'bot'
  const mine = control === 'user' && !lost
  const { send, error } = useBrowserSend(store, id, mine)
  const stage = useRef<HTMLDivElement>(null)
  const keys = useRef<HTMLTextAreaElement>(null)
  useBrowserInput({ stage, keys, picture, enabled: mine && !open?.dialog, send })
  // The answer to a page's question was given on a button of the view: the keyboard goes back to the page.
  const asked = !!open?.dialog
  useEffect(() => {
    if (mine && !asked) keys.current?.focus({ preventScroll: true })
  }, [mine, asked])
  // Closing gives the browser back: the user has it (also before the first picture: opening the browser takes it over),
  // or asked for it and the computer hasn't answered yet.
  const givesBack = useRef(!watching && store.openBrowser(id)?.control === 'user')
  useEffect(() => { if (frame) givesBack.current = !watching && mine }, [frame, mine, watching])
  useEffect(() => () => {
    if (givesBack.current) void store.controlBrowser(id, false)
  }, [store, id])
  const takeOrGive = () => {
    if (!mine && !watching) givesBack.current = true
    void store.controlBrowser(id, !mine, open?.instance)
  }
  const note = error ?? (lost ? 'The connection to the browser was lost. Trying again…' : null)
  return (
    <SheetPage className="browser-view">
      {!watching && <ModalHeader
        icon="globe"
        title={tr('Browser')}
        subtitle={frame?.open === false ? undefined : browserControlNote(control, name, tr)}
        trailing={open ? (
          <>
            <Button kind={mine ? 'primary' : 'secondary'} disabled={control === 'elsewhere'} onClick={takeOrGive}>{mine ? 'Hand back' : 'Take over'}</Button>
            <IconButton title="Close the browser" icon="power" onClick={() => store.stopBrowser(id)} />
          </>
        ) : null}
      />}
      {watching && open && <HStack gap={8} className="browser-view-bar">
        <Text size="caption" role="status">{browserControlNote(control, name, tr)}</Text>
        <Button disabled={!open.instance || control === 'elsewhere'} onClick={takeOrGive}>{mine ? 'Hand back' : 'Take over'}</Button>
      </HStack>}
      <BrowserBar url={open?.url ?? ''} mine={mine && !open?.dialog} send={send} />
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
function PageQuestion({ dialog, mine, send }: { dialog: BrowserDialog; mine: boolean; send: (input: BrowserInput) => void }) {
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
