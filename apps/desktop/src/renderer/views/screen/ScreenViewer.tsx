import { TextArea } from '../../components/Primitives'
import { useEffect, useRef, useState } from 'react'
import { DropdownMenu, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { fill } from '@shared/fill'
import { useModel } from '../../lib/observable'
import { screenAvailable, screenHolder, screenNotice } from '../../lib/screen-state'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import type { BotStore } from '../../store/bot-store'
import type { ScreenSession } from '../../store/screen-session'
import { Notice, ScreenPrompt } from './ScreenNotice'
import { usePauseWhenIdle } from './use-idle-pause'
import { useScreenInput } from './use-screen-input'
import { screenComputer, useScreenSession, useVideo, useViewSize } from './use-screen-session'
import './screen-viewer.css'

/**
 * Another computer's screen in a sheet over the window (the iPhone's `ScreenView`): the picture, and the mouse and
 * keyboard over it once you take over from the bots. Opened to watch a bot (`watching`), it starts by looking.
 */
export function ScreenViewer({ store, watching }: { store: BotStore; watching: string | null }) {
  const tr = useTr()
  useModel(store)
  useScreenViewed('remote_screen')
  const screen = store.screen
  const online = store.connection.kind === 'online'
  const available = online && screenAvailable(screen)
  const [paused, setPaused] = useState(false)
  // The display picked from Displays, for the session a pause or an outage starts next.
  const picked = useRef<number | null>(null)
  const session = useScreenSession(store, available && !paused, picked)
  const [interactive, setInteractive] = useState(false)
  const tookOver = useRef(false)
  /** Whether the user wants the controls: at first unless this opened to watch a bot, then what they last chose. */
  const wanted = useRef(!watching)
  const stage = useRef<HTMLDivElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  const keys = useRef<HTMLTextAreaElement>(null)
  const canControl = screen?.input === true
  useScreenInput({ stage, video, keys }, { session, enabled: interactive, remote: screen?.platform ?? '' })

  // Take the controls (bots may still look); hand them back when this closes or control isn't allowed.
  const control = (on: boolean) => {
    const allowed = on && canControl
    setInteractive(allowed)
    if (allowed) keys.current?.focus({ preventScroll: true })
    if (allowed === tookOver.current) return
    tookOver.current = allowed
    store.screenTakeover(allowed)
  }
  const choose = (on: boolean) => {
    wanted.current = on
    control(on)
  }
  // Each session (a new one replaces it after an outage) and control allowed again bring the user's choice back.
  useEffect(() => {
    if (!canControl) control(false)
    else if (session) control(wanted.current)
  }, [session, canControl])
  // Back live after a failure or a long outage, the host may have handed control back to the bots when its last
  // viewer went: ask again.
  const live = session?.phase.kind === 'live'
  usePauseWhenIdle(live, () => setPaused(true), 'remote_screen')
  useEffect(() => {
    if (live && tookOver.current && store.screen?.userControl === false) store.screenTakeover(true)
  }, [live])
  useEffect(() => () => {
    if (tookOver.current) store.screenTakeover(false)
  }, [store])

  useVideo(video, session)
  useViewSize(stage, session)

  const holder = screenHolder(screen ?? null, (id) => store.bots.get(id)?.name)
  const subtitle = holder && !interactive ? fill(tr('{name} is using the computer'), { name: holder }) : undefined
  const displays = screen?.displays ?? []
  const trailing = session ? (
    <>
      {session.remoteClipboard !== null ? (
        <IconButton title="Copy from computer" icon="doc.on.clipboard.fill" onClick={() => {
          const text = session.takeRemoteClipboard()
          if (text) void navigator.clipboard.writeText(text)
        }} />
      ) : null}
      {displays.length > 1 ? (
        <DropdownMenu className="icon-button tw:grid tw:[place-items:center] tw:text-secondary tw:flex-none tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:[&:hover:not(:disabled)]:text-text tw:[&:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.08)] tw:[&:active:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&.selected]:bg-accent-fill tw:[&.selected]:text-on-accent tw:disabled:opacity-35 screen-viewer-menu tw:w-7 tw:h-7 tw:[border-radius:8px]" title={tr('Displays')} items={() => displays.map((d) => ({
          title: d.name, icon: 'display', verbatim: true, selected: d.id === session.display.id, action: () => {
            picked.current = d.id
            session.switchDisplay(d)
          },
        }))}>
          <Icon name="display.2" size={14} weight="medium" />
        </DropdownMenu>
      ) : null}
      <IconButton title={interactive ? 'Hand back to bots' : 'Take over'} icon={interactive ? 'hand.raised.slash' : 'hand.raised'} selected={interactive} disabled={!canControl} onClick={() => choose(!interactive)} />
    </>
  ) : null

  return (
    <SheetPage className="screen-viewer">
      <ModalHeader icon="display" title={store.hostName} subtitle={subtitle} trailing={trailing} />
      <div ref={stage} className="screen-viewer-stage tw:relative tw:flex-1 tw:min-h-0 tw:[margin:8px_12px_12px] tw:[border-radius:var(--radius-m)] tw:overflow-hidden tw:[background:#000] tw:grid tw:[place-items:center]">
        <video ref={video} className="screen-viewer-video tw:absolute tw:inset-0 tw:w-full tw:h-full tw:object-contain" autoPlay muted playsInline hidden={!session?.video} />
        <TextArea ref={keys} className="screen-viewer-keys tw:absolute tw:left-0 tw:top-0 tw:[width:1px] tw:[height:1px] tw:opacity-0 tw:[resize:none] tw:pointer-events-none" aria-label={tr('Keyboard for the remote screen')} autoComplete="off" autoCorrect="off" spellCheck={false} tabIndex={-1}
          data-captures-keys={interactive && live ? '' : undefined} />
        {paused && available ? <ScreenPrompt kind="paused" onClick={() => setPaused(false)} /> : <ScreenStatus store={store} session={session} available={available} canControl={canControl} />}
      </div>
    </SheetPage>
  )
}

function ScreenStatus({ store, session, available, canControl }: { store: BotStore; session: ScreenSession | null; available: boolean; canControl: boolean }) {
  const tr = useTr()
  const notice = screenNotice(screenComputer(store), session, available, tr)
  if (notice) return <Notice {...notice} />
  const note = !canControl ? tr('View only. To allow control, open Codync → Settings → Computer access on the computer.') : session?.lastError ? tr(session.lastError) : null
  return note ? <Text className="screen-viewer-note tw:absolute tw:bottom-4 tw:[left:50%] tw:[transform:translateX(-50%)] tw:[max-width:calc(100%_-_32px)] tw:py-2 tw:px-3 tw:[border-radius:var(--radius-s)] tw:[background:rgba(0,_0,_0,_0.6)] tw:[color:rgba(255,_255,_255,_0.85)] tw:text-center" size="caption" tone="secondary">{note}</Text> : null
}
