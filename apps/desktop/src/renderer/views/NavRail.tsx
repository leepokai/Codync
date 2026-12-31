import { Action } from '../components/Primitives'
import { createContext, useEffect, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'
import type { MorePage } from '@shared/analytics'
import { railCrowded, railOverflows } from '@shared/chat-layout'
import { fill } from '@shared/fill'
import { IconButton } from '../components/Controls'
import { Icon } from '../components/Icon'
import { NotificationDot } from '../components/NotificationDot'
import { topDot, type Dot } from '@shared/dot'
import { AnchoredMenu, type MenuItem } from '../components/Menu'
import { useModel } from '../lib/observable'
import type { BotRef } from '../lib/bot-ref'
import { useTr } from '../lib/use-language'
import { useAccount } from '../store/account'
import { analytics, reportRailMore } from '../store/analytics'
import { useApp } from '../store/context'
import { ProfileAvatar } from './ProfileAvatar'
import { UpdateBadge } from './UpdateButton'
import type { MarketplaceFocus } from './marketplace/market-models'
import './nav-rail.css'

/** What the chat window shows: one entry of the rail each. */
/** Opens Extensions on a computer, from deep in a view (the model panel's add agent, a bot's Add login profile…),
 * optionally on one tab and agent. */
export const OpenMarketplace = createContext<((computerId: string, focus?: MarketplaceFocus) => void) | null>(null)

/** Opens a bot's chat (a group's too) on the Bots page, from deep in a view (a group chat's row). */
export const OpenBot = createContext<((ref: BotRef) => void) | null>(null)

/** Opens the Network page, from deep in a view (a bot's Other computers, while this computer is in no network). */
export const OpenNetwork = createContext<(() => void) | null>(null)

export type AppPage = 'bots' | 'threads' | 'workflows' | 'browser' | 'computers' | 'network' | 'marketplace' | 'usage' | 'settings'

interface Entry { id: AppPage; title: string; icon: string }
interface MoreEntry extends Entry { id: MorePage }

const ENTRIES: Entry[] = [
  { id: 'bots', title: 'Bots', icon: 'bot' },
  { id: 'threads', title: 'Threads', icon: 'checklist' },
  { id: 'workflows', title: 'Workflows', icon: 'flowchart' },
  { id: 'browser', title: 'Browser', icon: 'globe' },
  { id: 'computers', title: 'Computers', icon: 'desktopcomputer' },
  { id: 'network', title: 'Network', icon: 'codync.network' },
  { id: 'marketplace', title: 'Extensions', icon: 'square.grid.2x2' },
  { id: 'usage', title: 'Usage', icon: 'gauge.with.dots.needle.33percent' },
]

/** The pages a low window keeps under More, all of them or none. */
const MORE: readonly AppPage[] = ['workflows', 'browser', 'network', 'marketplace'] satisfies MorePage[]
const goesUnderMore = (entry: Entry): entry is MoreEntry => MORE.includes(entry.id)

/** A page's rail icon, also shown beside its list's title. */
export const pageIcon = (page: AppPage) => ENTRIES.find((entry) => entry.id === page)?.icon ?? 'gearshape'

interface Pages {
  /** The page shown. */
  page: AppPage
  go: (page: AppPage) => void
  dots: Partial<Record<AppPage, Dot | null>>
}

/**
 * The window's pages down its leading edge, icons only: Bots, Threads, Workflows (`workflows`: while a computer
 * offers them), Browser, Computers, Network, Extensions and Usage,
 * then an available update, the account notice, Settings and the account's avatar, which opens the account's menu. `dots`
 * marks an entry with the highest notification dot of what is in it (Bots, Threads, Extensions), no count;
 * `approvals` counts the devices waiting to be let in (on Computers). In a window too low to leave a place empty between
 * the pages and what is under them, More stands for four of the pages (`MORE`).
 */
export function NavRail({ page, go, dots, approvals, workflows }: Pages & { approvals: number; workflows: boolean }) {
  const entries = ENTRIES.filter((entry) => workflows || entry.id !== 'workflows')
  const underMore = entries.filter(goesUnderMore)
  const { box, room } = useRoom()
  const crowded = railCrowded(entries.length, room)
  return (
    <nav className="nav-rail drag">
      <div ref={box} className="nav-rail-pages">
        {entries.map((entry) => {
          if (crowded && goesUnderMore(entry)) return entry === underMore[0] ? <MoreButton key="more" entries={underMore} fits={!railOverflows(entries.length - underMore.length + 1, room)} page={page} go={go} dots={dots} /> : null
          return (
            <PageButton key={entry.id} {...entry} page={page} go={go} dot={dots[entry.id]}>
              {entry.id === 'computers' && approvals ? <span className="nav-rail-count" aria-hidden>{approvals}</span> : null}
            </PageButton>
          )
        })}
      </div>
      <div className="nav-rail-foot">
        <AccountNotice />
        <UpdateBadge size={32} />
        <PageButton id="settings" title="Settings" icon="gearshape" page={page} go={go} />
        <AccountButton />
      </div>
    </nav>
  )
}

/**
 * The height the rail has for its pages: what its foot leaves of the window. The box is that high whatever stands in it
 * (nav-rail.css), so folding entries into More never changes what is measured, and one height always looks one way.
 */
function useRoom() {
  const box = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState(Infinity)
  useLayoutEffect(() => {
    const el = box.current!
    const measure = () => setRoom(el.clientHeight)
    // Before the first paint, so a low window never opens with the whole rail.
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])
  return { box, room }
}

/** One place on the rail, named by its tooltip: a page, More, the account. */
function RailButton({ title, selected, ...props }: Omit<ComponentProps<typeof Action>, 'className' | 'aria-label'> & { title: string; selected: boolean }) {
  const tr = useTr()
  return <Action {...props} className={`nav-rail-entry no-drag ${selected ? 'selected' : ''}`} title={tr(title)} aria-label={tr(title)} />
}

/** A rail icon with the notification dot of what is behind it. */
function RailIcon({ name, dot }: { name: string; dot?: Dot | null }) {
  return (
    <>
      <Icon name={name} size={16} weight="medium" />
      {dot ? <span className="nav-rail-dot"><NotificationDot dot={dot} /></span> : null}
    </>
  )
}

function PageButton({ id, title, icon, page, go, dot, children }: Entry & Pick<Pages, 'page' | 'go'> & { dot?: Dot | null; children?: ReactNode }) {
  const shown = id === page
  return (
    <RailButton data-page={id} title={title} selected={shown} aria-current={shown ? 'page' : undefined} onClick={() => go(id)}>
      <RailIcon name={icon} dot={dot} />
      {children}
    </RailButton>
  )
}

/** A place on the rail that opens a menu. `current`: the page shown is one of its rows. */
function MenuButton({ title, current = false, items, children }: { title: string; current?: boolean; items: () => MenuItem[]; children: ReactNode }) {
  const button = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  return (
    <>
      <RailButton ref={button} title={title} selected={current || open} aria-current={current || undefined} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {children}
      </RailButton>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={button} items={items} />
    </>
  )
}

/** The pages a low window keeps together, in a menu: the one shown is checked, and each has its dot, the highest of them on
 * More. `fits`: the rail has room for the rest, as it should. */
function MoreButton({ entries, fits, page, go, dots }: Pages & { entries: MoreEntry[]; fits: boolean }) {
  useEffect(() => reportRailMore(fits), [fits])
  const items = (): MenuItem[] => entries.map(({ id, title, icon }) => ({
    title, icon, dot: dots[id], selected: id === page,
    action: () => {
      if (id === page) return
      analytics.track({ event: 'rail_more_used', page: id })
      go(id)
    },
  }))
  return (
    <MenuButton title="More" current={entries.some(({ id }) => id === page)} items={items}>
      <RailIcon name="circle.grid.2x2" dot={topDot(entries.map(({ id }) => dots[id]))} />
    </MenuButton>
  )
}

/** The account's avatar: who is signed in, with signing out and deleting the account, or the ways to sign in. */
function AccountButton() {
  const account = useAccount()
  const items = (): MenuItem[] =>
    account.isSignedIn
      ? [
          { title: account.user?.email ?? 'Signed in', verbatim: !!account.user?.email, disabled: true, action: () => {} },
          { title: 'Sign out', icon: 'rectangle.portrait.and.arrow.right', divider: true, action: () => void account.signOut() },
          { title: 'Delete account', icon: 'trash', destructive: true, action: () => account.askToDelete() },
        ]
      : [
          { title: 'Not signed in', disabled: true, action: () => {} },
          { title: 'Continue with Apple', divider: true, action: () => void account.signIn('apple') },
          { title: 'Continue with Google', action: () => void account.signIn('google') },
          { title: 'Continue with GitHub', action: () => void account.signIn('github') },
        ]
  return <MenuButton title="Account" items={items}><ProfileAvatar /></MenuButton>
}

/**
 * This computer is in another account than the one signed in here (`CloudModel.mismatch`): a tinted icon with the
 * notice as its tooltip, which asks about the move again.
 */
function AccountNotice() {
  const tr = useTr()
  const app = useApp()
  useAccount()
  useModel(app.cloud)
  useModel(app.local)
  const mismatch = app.cloud.mismatch
  if (!mismatch) return null
  const text = mismatch.email ? fill(tr(`This computer is in {name}'s account`), { name: mismatch.email }) : tr('This computer is in another account')
  return <IconButton title={text} icon="exclamationmark.circle.fill" size={36} className="nav-rail-notice no-drag" onClick={() => app.cloud.reconsiderMove()} />
}
