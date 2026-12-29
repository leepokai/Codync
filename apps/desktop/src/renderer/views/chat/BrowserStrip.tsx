import { useEffect, useState } from 'react'
import { Action, TextInput } from '../../components/Primitives'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { useModel } from '../../lib/observable'

interface Frame {
  open: boolean
  number: number
  control: 'bot' | 'user' | 'elsewhere'
  picture?: { jpeg: string }
  dialog?: { text: string; kind: string }
  url?: string
}

export function BrowserStrip({ botId }: { botId: string }) {
  const store = useStore()
  useModel(store)
  const tr = useTr()
  const [watching, watch] = useState<string>()
  const tab = store.browser?.open?.find(t => t.botId === botId)
  useEffect(() => { if (!tab) watch(undefined) }, [tab])
  if (!tab) return null
  return <HStack justify="center">
    <Action onClick={() => watch(botId)}>{tr('Browser')} · {tab.site || tr('Open')}{tab.asks ? ' · ' + tr('Needs you') : ''}</Action>
    {watching === botId && <Sheet open width={960} onClose={() => watch(undefined)}>
      <BrowserView key={botId} botId={botId} />
    </Sheet>}
  </HStack>
}

function BrowserView({ botId }: { botId: string }) {
  const store = useStore()
  const tr = useTr()
  const [frame, show] = useState<Frame>()
  const [failed, fail] = useState(false)
  const [busy, changing] = useState(false)
  const [attempt, retry] = useState(0)
  const mine = !failed && !busy && frame?.control === 'user'
  useEffect(() => {
    let stopped = false
    async function watch() {
      const client = await store.ready()
      let after = 0
      let picture: Frame['picture']
      while (!stopped) {
        const next = await client.call<Frame>('browserFrame', { botId, after })
        if (stopped) return
        if (!next.open) { fail(true); return }
        after = next.number
        picture = next.picture ?? picture
        show({ ...next, picture })
      }
    }
    void watch().catch(() => { if (!stopped) fail(true) })
    return () => { stopped = true }
  }, [store, botId, attempt])
  async function change(method: 'browserControl' | 'browserStop') {
    changing(true)
    try {
      await (await store.ready()).call(method, { botId, take: !mine })
      show(undefined)
      retry(n => n + 1)
    } catch { fail(true) } finally { changing(false) }
  }
  function input(...inputs: object[]) {
    if (mine) void store.ready().then(c => c.call('browserInput', { botId, inputs })).catch(() => fail(true))
  }
  return <SheetPage>
    <ModalHeader title={tr('Browser')} subtitle={frame?.url} trailing={<HStack gap={12}>
      {failed ? <Action onClick={() => { fail(false); show(undefined); retry(n => n + 1) }}>{tr('Try again')}</Action> :
        <Action disabled={!frame || busy || frame.control === 'elsewhere'} onClick={() => void change('browserControl')}>
          {mine ? tr('Hand back to bots') : tr('Take over')}
        </Action>}
      <Action disabled={busy} onClick={() => void change('browserStop')}>{tr('Stop')}</Action>
    </HStack>} />
    {frame?.picture && <img alt={tr('Browser')} draggable={false} src={'data:image/jpeg;base64,' + frame.picture.jpeg}
      style={{ display: 'block', maxWidth: '100%', maxHeight: '62vh', margin: 'auto', cursor: mine ? 'crosshair' : 'default' }}
      onClick={e => {
        const r = e.currentTarget.getBoundingClientRect()
        const at = { type: 'pointer', x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height }
        input({ ...at, phase: 'down' }, { ...at, phase: 'up' })
      }}
      onWheel={e => {
        const r = e.currentTarget.getBoundingClientRect()
        input({ type: 'scroll', x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height, dx: e.deltaX, dy: e.deltaY })
      }} />}
    {mine && <HStack gap={10}>
      {frame?.dialog && <span>{frame.dialog.text}</span>}
      <TextInput type="password" autoComplete="off" placeholder={tr('Text')} onKeyDown={e => {
        if (e.key !== 'Enter' || e.nativeEvent.isComposing) return
        const text = e.currentTarget.value
        e.currentTarget.value = ''
        if (frame?.dialog) input({ type: 'dialog', accept: true, text })
        else input(text ? { type: 'text', text } : { type: 'key', key: 'Enter' })
      }} />
      {frame?.dialog ? <Action onClick={() => input({ type: 'dialog', accept: false })}>{tr('Cancel')}</Action> :
        ['Tab', 'Backspace', 'Enter'].map(key => <Action key={key} onClick={() => input({ type: 'key', key })}>{tr(key)}</Action>)}
    </HStack>}
  </SheetPage>
}
