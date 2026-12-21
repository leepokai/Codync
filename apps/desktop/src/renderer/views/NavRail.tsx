import { Action } from '../components/Primitives'
import { createContext, useRef, useState } from 'react'
import { fill } from '@shared/fill'
import { IconButton } from '../components/Controls'
import { Icon } from '../components/Icon'
import { NotificationDot } from '../components/NotificationDot'
import type { Dot } from '@shared/dot'
import { AnchoredMenu, type MenuItem } from '../components/Menu'
import { useModel } from '../lib/observable'
import type { BotRef } from '../lib/bot-ref'
import { useTr } from '../lib/use-language'
import { useAccount } from '../store/account'
import { useApp } from '../store/context'
import { ProfileAvatar } from './ProfileAvatar'
import { UpdateBadge } from './UpdateButton'
import type { ExtensionFocus } from './marketplace/market-models'
import './nav-rail.css'

/** What the chat window shows: one entry of the rail each. */
/** Opens Extensions on a computer, from deep in a view (the model panel's add agent, a bot's Add login profile…),
 * optionally on one tab and agent. */
export const OpenExtensions = createContext<((computerId: string, focus?: ExtensionFocus) => void) | null>(null)

/** Opens a bot's chat (a group's too) on the Bots page, from deep in a view (a group chat's row). */
export const OpenBot = createContext<((ref: BotRef) => void) | null>(null)
/** Opens a task's thread on the Threads page, from deep in a view (a plan's links, a `Planning · …` notice whose thread
 * the chat's panel can't show). */
export const OpenThread = createContext<((ref: BotRef, taskId: string) => Promise<boolean>) | null>(null)

/** Opens the Network page, from deep in a view (a bot's Other computers, while this computer is in no network). */
export const OpenNetwork = createContext<(() => void) | null>(null)

export type AppPage = 'bots' | 'threads' | 'workflows' | 'computers' | 'network' | 'extensions' | 'usage' | 'settings'

const ENTRIES: { id: AppPage; title: string; icon: string }[] = [
  { id: 'bots', title: 'Bots', icon: 'bot' },
  { id: 'threads', title: 'Threads', icon: 'checklist' },
  { id: 'workflows', title: 'Workflows', icon: 'flowchart' },
  { id: 'computers', title: 'Computers', icon: 'desktopcomputer' },
  { id: 'network', title: 'Network', icon: 'codync.network' },
  { id: 'extensions', title: 'Extensions', icon: 'square.grid.2x2' },
  { id: 'usage', title: 'Usage', icon: 'gauge.with.dots.needle.33percent' },
]

/** A page's rail icon, also shown beside its list's title. */
export const pageIcon = (page: AppPage) => ENTRIES.find((entry) => entry.id === page)?.icon ?? 'gearshape'

/**
 * The window's pages down its leading edge, icons only: Bots, Threads, Workflows (`workflows`: while a computer
 * offers them), Computers, Network, Extensions and Usage,
 * then an available update, the account notice, Settings and the account's avatar, which opens the account's menu. `dots`
 * marks an entry with the highest notification dot of what is in it (Bots, Threads, Extensions), no count;
 * `approvals` counts the devices waiting to be let in (on Computers).
 */
export function NavRail({ page, go, dots, approvals, workflows }: { page: AppPage; go: (page: AppPage) => void; dots: Partial<Record<AppPage, Dot | null>>; approvals: number; workflows: boolean }) {
  const tr = useTr()
  return (
    <nav className="nav-rail tw:flex-none tw:w-16 tw:h-full tw:[padding:10px_0_12px] tw:flex tw:flex-col tw:items-center tw:gap-1 tw:bg-window-chrome drag">
      {ENTRIES.filter((entry) => workflows || entry.id !== 'workflows').map(({ id, title, icon }) => (
        <Action key={id} data-page={id} className={`nav-rail-entry tw:relative tw:flex-none tw:w-10 tw:h-10 tw:[border-radius:var(--radius-m)] tw:grid tw:[place-items:center] tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.05)] tw:hover:text-text tw:[&.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&.selected]:text-text no-drag ${id === page ? 'selected' : ''}`} title={tr(title)} aria-label={tr(title)} aria-current={id === page ? 'page' : undefined} onClick={() => go(id)}>
          <Icon name={icon} size={16} weight="medium" />
          {dots[id] ? <span className="nav-rail-dot tw:absolute tw:[top:5px] tw:[right:5px] tw:flex"><NotificationDot dot={dots[id]} /></span> : null}
          {id === 'computers' && approvals ? <span className="nav-rail-count tw:absolute tw:top-0.5 tw:right-0.5 tw:[min-width:15px] tw:[height:15px] tw:py-0 tw:px-1 tw:rounded-full tw:bg-accent-fill tw:text-on-accent tw:[font-size:10px] tw:font-semibold tw:[line-height:15px] tw:text-center tw:tabular-nums" aria-hidden>{approvals}</span> : null}
        </Action>
      ))}
      <span className="nav-rail-space tw:flex-1" />
      <AccountNotice />
      <UpdateBadge size={32} />
      <Action data-page="settings" className={`nav-rail-entry tw:relative tw:flex-none tw:w-10 tw:h-10 tw:[border-radius:var(--radius-m)] tw:grid tw:[place-items:center] tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.05)] tw:hover:text-text tw:[&.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&.selected]:text-text no-drag ${page === 'settings' ? 'selected' : ''}`} title={tr('Settings')} aria-label={tr('Settings')} aria-current={page === 'settings' ? 'page' : undefined} onClick={() => go('settings')}>
        <Icon name="gearshape" size={16} weight="medium" />
      </Action>
      <AccountButton />
    </nav>
  )
}

/** The account's avatar: who is signed in, with signing out and deleting the account, or the ways to sign in. */
function AccountButton() {
  const tr = useTr()
  const account = useAccount()
  const button = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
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
  return (
    <>
      <Action ref={button} className={`nav-rail-entry tw:relative tw:flex-none tw:w-10 tw:h-10 tw:[border-radius:var(--radius-m)] tw:grid tw:[place-items:center] tw:text-secondary tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.05)] tw:hover:text-text tw:[&.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&.selected]:text-text no-drag ${open ? 'selected' : ''}`} title={tr('Account')} aria-label={tr('Account')} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <ProfileAvatar />
      </Action>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={button} items={items} />
    </>
  )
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
  return <IconButton title={text} icon="exclamationmark.circle.fill" size={36} className="nav-rail-notice tw:[&.icon-button]:[color:var(--attention)] tw:[&.icon-button]:[background:color-mix(in_srgb,_var(--attention)_24%,_transparent)] tw:[&.icon-button:hover]:[background:color-mix(in_srgb,_var(--attention)_32%,_transparent)] no-drag" onClick={() => app.cloud.reconsiderMove()} />
}
