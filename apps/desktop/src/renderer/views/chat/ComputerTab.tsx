import { Action } from '../../components/Primitives'
import type { Bot } from '@shared/models'
import { useEffect, useRef, useState } from 'react'
import { RowLabel, Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { fill } from '@shared/fill'
import { computerUseImpossible, computerUseNote } from '../../lib/screen-capability'
import { screenAvailable, screenHolder, screenNotice } from '../../lib/screen-state'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import type { BotStore } from '../../store/bot-store'
import { useApp, useStore } from '../../store/context'
import { ComputerBadge } from '../ComputerBadge'
import { OtherComputers } from './OtherComputers'
import { Notice, ScreenPrompt, type ScreenPromptKind } from '../screen/ScreenNotice'
import { usePauseWhenIdle } from '../screen/use-idle-pause'
import { screenComputer, useScreenSession, useVideo, useViewSize, useWindowShown } from '../screen/use-screen-session'

/** The computer the bot lives on: how it is, a live look at its screen (watch the bot, click to take over), and whether
 * the bot may use it; then the user's other computers it may work on. This computer's own screen is right here, so it
 * has no picture. */
export function ComputerTab({ bot }: { bot: Bot }) {
  const tr = useTr()
  const app = useApp()
  const store = useStore()
  useScreenViewed('bot_computer')
  return (
    <>
      <div className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] computer-tab-card tw:flex tw:flex-col tw:gap-2.5 tw:p-3">
        <HStack gap={8} className="computer-tab-header tw:py-0 tw:px-0.5 tw:[font-size:var(--text-body)] tw:text-text">
          <ComputerBadge computer={store.computer} size={20} />
          <Text weight="medium" truncate grow>{store.hostName}</Text>
          <Text size="caption" tone={store.shownConnection.kind === 'online' || store.isAsleep ? 'secondary' : 'attention'}>{tr(store.connectionLabel)}</Text>
        </HStack>
        {store !== app.local ? <ScreenPreview store={store} bot={bot} /> : null}
      </div>
      <ComputerUse bot={bot} />
      <OtherComputers bot={bot} />
    </>
  )
}

/** The screen, view only, once clicked and while this tab and the window show; it lets go while the full viewer has it,
 * and pauses when nobody touches the window for a while. */
function ScreenPreview({ store, bot }: { store: BotStore; bot: Bot }) {
  const tr = useTr()
  const app = useApp()
  const online = store.connection.kind === 'online'
  const available = online && screenAvailable(store.screen)
  const viewing = app.screenComputer === store.computer.id
  const shown = useWindowShown()
  /** Why the picture waits for a click; null once clicked. */
  const [prompt, setPrompt] = useState<ScreenPromptKind | null>('start')
  // A hidden window (closed to the background, minimized) asks again next time, like leaving the tab.
  useEffect(() => {
    if (!shown) setPrompt('start')
  }, [shown])
  const session = useScreenSession(store, !prompt && available && !viewing && shown)
  const area = useRef<HTMLDivElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  useVideo(video, session)
  useViewSize(area, session)
  const asking = available && !viewing ? prompt : null
  const notice = viewing || asking ? null : screenNotice(screenComputer(store), session, available, tr)
  const agentId = store.screen?.agentBot ?? null
  const holder = screenHolder(store.screen, (id) => store.bots.get(id)?.name)
  const live = session?.phase.kind === 'live'
  usePauseWhenIdle(live, () => setPrompt('paused'), 'bot_computer')
  return (
    <div ref={area} className="computer-tab-screen tw:relative tw:[aspect-ratio:16_/_10] tw:[border-radius:var(--radius-m)] tw:overflow-hidden tw:[background:#000] tw:grid tw:[place-items:center]">
      <video ref={video} className="screen-viewer-video tw:absolute tw:inset-0 tw:w-full tw:h-full tw:object-contain" autoPlay muted playsInline hidden={!session?.video} />
      {asking ? <ScreenPrompt compact kind={asking} onClick={() => setPrompt(null)} /> : null}
      {notice ? <Notice {...notice} compact /> : null}
      {live ? (
        <Action className="computer-tab-open tw:absolute tw:inset-0 tw:p-0 tw:[border:none] tw:[background:none] tw:cursor-pointer tw:focus-visible:[outline:2px_solid_var(--accent)] tw:focus-visible:[outline-offset:-2px] tw:focus-visible:[border-radius:var(--radius-m)] tw:[&:hover_.computer-tab-expand]:opacity-100" title={tr('Open the screen')} aria-label={tr('Open the screen')}
          onClick={() => app.openScreen(store.computer.id, agentId === bot.id ? bot.id : null)}>
          {holder ? <span className="computer-tab-agent tw:absolute tw:top-2 tw:left-2 tw:[max-width:calc(100%_-_16px)] tw:[padding:3px_8px] tw:[border-radius:999px] tw:[background:rgba(0,_0,_0,_0.6)] tw:[color:rgba(255,_255,_255,_0.9)] tw:[font-size:var(--text-caption)] tw:font-medium tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{fill(tr('{name} is using the computer'), { name: holder })}</span> : null}
          <span className="computer-tab-expand tw:absolute tw:right-2 tw:bottom-2 tw:grid tw:[place-items:center] tw:w-6 tw:h-6 tw:[border-radius:999px] tw:[background:rgba(0,_0,_0,_0.6)] tw:[color:#fff] tw:opacity-70 tw:[transition:opacity_var(--hover)]"><Icon name="arrow.up.left.and.arrow.down.right" size={11} weight="semibold" /></span>
        </Action>
      ) : null}
    </div>
  )
}

/** Whether this bot may use the computer, switched right here (also in Settings). */
function ComputerUse({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const screen = store.screen
  if (!screen) return null
  return (
    <div className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] details-switch tw:flex tw:items-center tw:gap-3 tw:py-3 tw:px-3.5 tw:[font-size:var(--text-body)] tw:text-text">
      <RowLabel grow label="Use the computer" detail={computerUseNote(screen, tr)} />
      <HStack as="span" align="stretch" className="details-switch-control tw:flex-none">
        <Switch label="Use the computer" on={bot.computer} disabled={store.isOffline || (!bot.computer && computerUseImpossible(screen))} onChange={(on) => store.setComputer(bot, on)} />
      </HStack>
    </div>
  )
}
