import { useEffect, useState } from 'react'
import type { BrowserDetails, OpenBrowser } from '@shared/models'
import { IconButton, Spinner } from '../../components/Controls'
import { Action } from '../../components/Primitives'
import { Text } from '../../components/Text'
import { openBrowserLabel } from '../../lib/browser-state'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { useScreenViewed } from '../../store/analytics'
import { StoreContext } from '../../store/context'
import { ComputerBadge } from '../ComputerBadge'
import { BrowserView } from './BrowserView'
import './browser-manager.css'

function conversation(store: BotStore, id: string) {
  const chat = store.bots.get(id)
  if (chat) return chat.name
  for (const bot of store.bots.values()) {
    const task = bot.work.find((item) => item.thread === id)
    if (task) return bot.plain ? task.title : [bot.name, task.title].join(' · ')
  }
  return null
}

export type BrowserPlace = { store: BotStore; id: string }

type Selection = { store: BotStore | null; picked: OpenBrowser | null | undefined }

export function BrowserIndex({ stores, store, picked, select }: Selection & { stores: BotStore[]; select: (place: BrowserPlace) => void }) {
  const tr = useTr()
  useScreenViewed('browser_sessions')
  return (
    <nav aria-label={tr('Browser')} className="roster browser-index">
      {!stores.length && <Text>{tr('No computer yet')}</Text>}
      {stores.map((host) => {
        const online = host.shownConnection.kind === 'online'
        const rows = host.browser?.open
        return (
          <section key={host.computer.id} aria-label={host.hostName}>
            <div className="browser-heading"><ComputerBadge computer={host.computer} size={16} /><Text truncate weight="medium">{host.hostName}</Text></div>
            {!online || !rows?.length ? (
              <Text tone="secondary">{tr(!online ? host.connectionLabel : !host.browser?.supported || !rows ? 'Unavailable' : 'No open browsers')}</Text>
            ) : rows.map((row) => {
              const label = openBrowserLabel(row, tr)
              return (
                <Action className="browser-session" key={row.botId} aria-current={store === host && picked?.botId === row.botId}
                  onClick={() => select({ store: host, id: row.botId })}>
                  <Text truncate>{conversation(host, row.botId) ?? tr('Thread')}</Text>
                  <Text truncate size="callout" tone={label.needsYou ? 'attention' : 'secondary'}>{label.text}</Text>
                </Action>
              )
            })}
          </section>
        )
      })}
    </nav>
  )
}

export function BrowserDetail({ store, picked, back }: Selection & { back: () => void }) {
  const tr = useTr()
  if (!store || !picked) return <div className="empty-detail"><Text tone="secondary">{tr('Select a browser')}</Text></div>
  return (
    <StoreContext.Provider value={store}>
      <Inspector key={JSON.stringify([store.computer.id, picked.botId])} store={store} row={picked} back={back} />
    </StoreContext.Provider>
  )
}

function Inspector({ store, row, back }: { store: BotStore; row: OpenBrowser; back: () => void }) {
  const tr = useTr()
  const [details, setDetails] = useState<BrowserDetails | null>()
  const [watch, setWatch] = useState(false)
  const [revision, refresh] = useState(0)
  const [tab, choose] = useState<{ instance: string; id: string }>()
  const id = row.botId
  useEffect(() => {
    let current = true
    setDetails(undefined)
    void store.inspectBrowser(id).then(
      (value) => { if (current) setDetails(value) },
      () => { if (current) setDetails(null) },
    )
    return () => { current = false }
  }, [id, store, revision, row.control, row.site, row.asks])
  const name = conversation(store, id) ?? tr('Thread')
  const active = details?.open ? details.tabs.find((item) => item.id === tab?.id && details.instance === tab.instance) ?? details.tabs[0] : null
  return (
    <section className="browser-inspector">
      <div className="browser-heading">
        <IconButton title="Back" icon="chevron.left" onClick={back} />
        <Text weight="medium" truncate>{store.hostName} · {name}</Text>
        {!watch && <IconButton title="Refresh" icon="arrow.clockwise" onClick={() => refresh((n) => n + 1)} />}
        <IconButton title={watch ? 'Close' : 'Watch'} icon={watch ? 'xmark' : 'eye'} onClick={() => setWatch(!watch)} />
      </div>
      {watch ? <BrowserView id={id} name={name} watching /> : (
        <div className="browser-tabs">
          <Text role="status">{tr(row.control === 'user' ? 'Taken over' : row.control === 'elsewhere' ? 'In another conversation' : row.asks ? 'Needs you' : 'Bot')}</Text>
          {details === undefined ? <Spinner size={18} /> : !details?.open ? <Text>{tr(details ? 'The browser is closed.' : 'Unavailable')}</Text> : (
            <>
              <Text tone="secondary">{tr('Idle')} · {details.inactiveSeconds}s</Text>
              {details.tabs.map((item, index) => (
                <Action key={item.id} className="browser-session" aria-current={active === item} onClick={() => choose({ instance: details.instance, id: item.id })}>
                  <Text truncate>{index + 1} · {item.site ?? tr('Blank page')}{index === 0 && ' · ' + tr('Current')}</Text>
                </Action>
              ))}
              <Text role="status">{active?.site ?? tr('Blank page')}</Text>
            </>
          )}
        </div>
      )}
    </section>
  )
}
