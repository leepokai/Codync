import { Action } from '../../components/Primitives'
import type { Bot } from '@shared/models'
import { useEffect, useRef, useState } from 'react'
import { Reveal, RowLabel, Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { fill } from '@shared/fill'
import { browserNote } from '../../lib/browser-state'
import { computerUseImpossible, computerUseNote } from '../../lib/screen-capability'
import { screenAvailable, screenHolder, screenNotice } from '../../lib/screen-state'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import type { BotStore } from '../../store/bot-store'
import { useApp, useStore } from '../../store/context'
import { BrowserLine } from '../bots/BrowserLine'
import { ComputerBadge } from '../ComputerBadge'
import { OtherComputers } from './OtherComputers'
import { Notice, ScreenPrompt, type ScreenPromptKind } from '../screen/ScreenNotice'
import { usePauseWhenIdle } from '../screen/use-idle-pause'
import { screenComputer, useScreenSession, useVideo, useViewSize, useWindowShown } from '../screen/use-screen-session'
import './computer-tab.css'

/** The computer the bot lives on: how it is, a live look at its screen (watch the bot, click to take over), whether
 * the bot may use it and whether it has a browser of its own; then the user's other computers it may work on. This
 * computer's own screen is right here, so it has no picture. */
export function ComputerTab({ bot }: { bot: Bot }) {
  const tr = useTr()
  const app = useApp()
  const store = useStore()
  useScreenViewed('bot_computer')
  return (
    <>
      <div className="outlined-card computer-tab-card">
        <HStack gap={8} className="computer-tab-header">
          <ComputerBadge computer={store.computer} size={20} />
          <Text weight="medium" truncate grow>{store.hostName}</Text>
          <Text size="caption" tone={store.shownConnection.kind === 'online' || store.isAsleep ? 'secondary' : 'attention'}>{tr(store.connectionLabel)}</Text>
        </HStack>
        {store !== app.local ? <ScreenPreview store={store} bot={bot} /> : null}
      </div>
      <ComputerUse bot={bot} />
      <OwnBrowser bot={bot} />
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
    <div ref={area} className="computer-tab-screen on-black">
      <video ref={video} className="screen-viewer-video" autoPlay muted playsInline hidden={!session?.video} />
      {asking ? <ScreenPrompt compact kind={asking} onClick={() => setPrompt(null)} /> : null}
      {notice ? <Notice {...notice} compact /> : null}
      {live ? (
        <Action className="computer-tab-open" title={tr('Open the screen')} aria-label={tr('Open the screen')}
          onClick={() => app.openScreen(store.computer.id, agentId === bot.id ? bot.id : null)}>
          {holder ? <span className="truncate computer-tab-agent">{fill(tr('{name} is using the computer'), { name: holder })}</span> : null}
          <span className="computer-tab-expand"><Icon name="arrow.up.left.and.arrow.down.right" size={11} weight="semibold" /></span>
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
    <div className="outlined-card details-switch">
      <RowLabel grow label="Use the computer" detail={computerUseNote(screen, tr)} />
      <HStack as="span" align="stretch" className="details-switch-control">
        <Switch label="Use the computer" on={bot.computer} disabled={store.isOffline || (!bot.computer && computerUseImpossible(screen))} onChange={(on) => store.setComputer(bot, on)} />
      </HStack>
    </div>
  )
}

/** Whether this bot has a browser of its own, with how its download goes and what the bot keeps in it. */
function OwnBrowser({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const browser = store.browser
  if (!browser) return null
  return (
    <div className="outlined-card">
      <div className="details-switch">
        <RowLabel grow label="Browser" detail={browserNote(browser, tr)} />
        <HStack as="span" align="stretch" className="details-switch-control">
          <Switch label="Browser" on={bot.browser} disabled={store.isOffline || (!bot.browser && !browser.supported)} onChange={(on) => store.setBrowser(bot, on)} />
        </HStack>
      </div>
      <Reveal show={bot.browser}>
        <BrowserLine bot={bot} browser={browser} opens className="computer-tab-browser-line" />
        {browser.preferences && <>
          <div className="details-switch">
            <RowLabel grow label="Sign-in reminders" />
            <HStack as="span" align="stretch" className="details-switch-control">
              <Switch label="Sign-in reminders" on={!browser.preferences.mutedBots.includes(bot.id)} disabled={store.isOffline}
                onChange={(reminders) => store.setBrowserPreference({ botId: bot.id, reminders })} />
            </HStack>
          </div>
          <div className="details-switch">
            <RowLabel grow label="Keep idle tabs for 30 minutes" detail="Applies to all bots on this computer. When off, idle tabs close after 10 minutes." />
            <HStack as="span" align="stretch" className="details-switch-control">
              <Switch label="Keep idle tabs for 30 minutes" on={browser.preferences.idleMinutes === 30} disabled={store.isOffline}
                onChange={(on) => store.setBrowserPreference({ idleMinutes: on ? 30 : 10 })} />
            </HStack>
          </div>
        </>}
      </Reveal>
    </div>
  )
}
