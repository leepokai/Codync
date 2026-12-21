import { counted } from '@shared/fill'
import { sshPending, sshSummary, sshStatusDetail } from '@shared/ssh-startup'
import { DropdownMenu } from '../components/Controls'
import { ComputerBadge } from './ComputerBadge'
import { Icon } from '../components/Icon'
import type { MenuItem } from '../components/Menu'
import { useApp } from '../store/context'
import { useSSH } from './settings/ssh-model'
import { connectionSummary } from '../lib/computer-roster'
import { useTr } from '../lib/use-language'

/** An empty exclusion list means all computers, including newly paired ones. */
export function computerSelection(all: string[], hidden: string) {
  const excluded = new Set(hidden.split(',').filter(Boolean))
  const visible = all.filter((id) => !excluded.has(id))
  const shown = visible.length ? visible : all
  const encoded = (ids: Set<string>) => [...ids].sort().join(',')
  return {
    shown,
    toggling(id: string) {
      if (!all.includes(id)) return encoded(new Set(all.filter((x) => !shown.includes(x))))
      const next = new Set(shown)
      if (next.has(id)) {
        if (next.size > 1) next.delete(id)
      } else next.add(id)
      return encoded(new Set(all.filter((x) => !next.has(x))))
    },
  }
}

/** The list's filter button: its menu holds the list's own choices (`options`: how it is grouped and sorted), then which computers show, with each one's connection (one still connecting over SSH leads to the Computers page, `manage`); its tip is the connection summary. */
export function ComputerFilterHeader({ hidden, setHidden, manage, options = [] }: { hidden: string; setHidden: (v: string) => void; manage: () => void; options?: MenuItem[] }) {
  const tr = useTr()
  const app = useApp()
  const ssh = useSSH()
  // A computer listed while its tunnel reconnects reads as offline among the others, not as a pending profile too.
  const pending = sshPending(ssh.state)
  const pendingSummary = sshSummary(pending.map((p) => ssh.status(p.id)), tr)
  const selection = computerSelection(app.computers.map((c) => c.id), hidden)
  const stores = selection.shown.map((id) => app.store(id)).filter((s) => !!s)
  const online = stores.filter((s) => s.shownConnection.kind === 'online').length
  const text = pendingSummary ? `${online ? `${counted(tr('%d connected'), online)} · ` : ''}${pendingSummary}` : connectionSummary(stores.map((s) => s.shownConnection), stores.some((s) => s.isWaking), tr)
  const items = (): MenuItem[] => {
    const list: MenuItem[] = [...options, { title: 'All computers', icon: 'desktopcomputer', divider: options.length > 0, selected: selection.shown.length === app.computers.length, keepsOpen: true, action: () => setHidden('') }]
    for (const c of app.computers) {
      const store = app.store(c.id)
      list.push({ title: store?.hostName ?? c.name, verbatim: true, detail: store?.connectionLabel,
        leading: <ComputerBadge computer={c} size={26} />, selected: selection.shown.includes(c.id), keepsOpen: true,
        action: () => setHidden(selection.toggling(c.id)) })
    }
    for (const p of pending) {
      const status = ssh.status(p.id)
      const detail = sshStatusDetail(status, false, tr)
      list.push({ title: p.name || p.host, verbatim: true, detail, icon: 'network', action: manage })
    }
    if (app.host.state.kind === 'notInstalled') list.push({ title: tr('Install host on this {device}').replaceAll('{device}', () => window.codync.platform === 'darwin' ? tr('Mac') : tr('computer')), icon: 'desktopcomputer', divider: true, action: () => window.codync.host.install() })
    if (app.host.state.kind === 'failed') list.push({ title: 'Try again on this computer', icon: 'arrow.clockwise', divider: true, action: () => window.codync.host.restart() })
    return list
  }
  // Marked while some computer is filtered out.
  const filtered = selection.shown.length < app.computers.length
  return (
    <DropdownMenu items={items} title={text} className={`computer-filter tw:flex-none tw:grid tw:[place-items:center] tw:w-8 tw:h-8 tw:[border:1px_solid_var(--chrome-stroke)] tw:rounded-full tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.05)] tw:[&.on]:[background:rgba(var(--text-rgb),_0.12)] ${filtered ? 'on' : ''}`}>
      <Icon name="line.3.horizontal.decrease" size={14} weight="medium" />
    </DropdownMenu>
  )
}
