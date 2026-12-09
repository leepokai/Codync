import { useState } from 'react'
import type { Backend } from '@shared/models'
import { CardSection, ChoicePicker } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { fill } from '@shared/fill'
import { Text, type Tone } from '../../components/Text'
import { useIntlLocale, useTr } from '../../lib/use-language'
import type { AgentMcp, AgentMcpServer } from '../../store/bot-store'
import './marketplace.css'

/** Account rows shown before "Show all". */
const FIRST = 4

const STATE: Record<AgentMcpServer['state'], { label: string; tone: Tone }> = {
  connected: { label: 'Connected', tone: 'tertiary' },
  needsAuth: { label: 'Needs authentication', tone: 'attention' },
  failed: { label: 'Failed', tone: 'danger' },
  unchecked: { label: 'Not checked', tone: 'tertiary' },
  disabled: { label: 'Disabled', tone: 'tertiary' },
}

/** The login profiles the picker lists: the default login, then the agent's own, an API key one marked as sharing the setup only. */
function loginOptions(backend: Backend, tr: (t: string) => string) {
  const named = (p: NonNullable<Backend['loginProfiles']>[number]) => {
    const name = p.name ?? p.label ?? p.email ?? p.id
    return p.kind === 'apiKey' ? `${name} · ${tr('Shared setup only')}` : name
  }
  return [{ id: '', label: 'Default login' }, ...(backend.loginProfiles ?? []).map((p) => ({ id: p.id, label: named(p) }))]
}

function checkedAgo(at: number, locale: string) {
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000))
  const format = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' })
  return minutes < 60 ? format.format(-minutes, 'minute') : minutes < 1440 ? format.format(-Math.round(minutes / 60), 'hour') : format.format(-Math.round(minutes / 1440), 'day')
}

function McpRow({ server }: { server: AgentMcpServer }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const { label, tone } = STATE[server.state]
  const body = (
    <HStack gap={10} align="center">
      <VStack gap={1} grow shrink>
        <Text size="subheadline" truncate>{server.name}</Text>
        {server.detail ? <Text size="caption" tone="tertiary" truncate>{server.detail}</Text> : null}
      </VStack>
      <Text size="footnote" tone={tone}>{tr(label)}</Text>
    </HStack>
  )
  // Only a state with a reason opens: its why shows on click.
  if (!server.reason) return <div className="mcp-row">{body}</div>
  return (
    <div className="mcp-row">
      <button className="mcp-row-button" aria-expanded={open} onClick={() => setOpen(!open)}>{body}</button>
      {open ? <Text size="caption" tone="secondary" className="mcp-reason fade-in">{server.reason}</Text> : null}
    </div>
  )
}

function Skeleton() {
  return (
    <VStack gap={10} className="mcp-skeleton" aria-label="Loading">
      {[0, 1, 2].map((i) => (
        <VStack key={i} gap={5} className="skeleton">
          <span className="skeleton-title" />
          <span className="skeleton-subtitle" />
        </VStack>
      ))}
    </VStack>
  )
}

/** What the card shows for one group of servers; the account group may be the sign-in hint or the empty line instead. */
function Group({ title, children }: { title: string; children: React.ReactNode }) {
  const tr = useTr()
  return (
    <VStack gap={4} className="mcp-group">
      <Text size="caption" weight="semibold" tone="secondary">{tr(title)}</Text>
      {children}
    </VStack>
  )
}

/**
 * The MCP servers an agent has on one login, read-only (`agentMcp`): the ones the login's account brings and the ones
 * from the setup every login shares. The picker in the title switches the login; the other rows of the agent stay.
 */
export function McpCard({ backend, profile, onProfile, signedIn, mcp, loading, failed, refresh }: {
  backend: Backend
  profile: string
  onProfile: (id: string) => void
  /** False while the picked login is signed out or expired: its account servers can't be read. */
  signedIn: boolean
  mcp: AgentMcp | null
  loading: boolean
  failed: boolean
  refresh: () => void
}) {
  const tr = useTr()
  const locale = useIntlLocale()
  const [all, setAll] = useState(false)
  const account = (mcp?.servers ?? []).filter((s) => s.group === 'account')
  const shared = (mcp?.servers ?? []).filter((s) => s.group === 'shared')
  const accountTitle = backend.id === 'codex' ? "This login's account · ChatGPT apps" : "This login's account"
  const hidden = all ? 0 : Math.max(0, account.length - FIRST)

  const refreshButton = (
    <button className="mcp-refresh" onClick={refresh} disabled={loading}>
      <Text size="caption" tone="accent">{tr('Refresh')}</Text>
    </button>
  )
  let content
  if (failed && !mcp) {
    content = (
      <HStack gap={8} align="center">
        <Text size="footnote" tone="danger">{tr("Couldn't load this login's connectors.")}</Text>
        {refreshButton}
      </HStack>
    )
  } else if (!mcp) {
    content = <Skeleton />
  } else {
    content = (
      <VStack gap={12}>
        <Group title={accountTitle}>
          {!signedIn ? <Text size="footnote" tone="tertiary">{tr("Sign in to see this login's connectors")}</Text>
            : account.length === 0 ? <Text size="footnote" tone="tertiary">{tr('No account connectors on this login')}</Text>
            : (
              <>
                {account.slice(0, all ? account.length : FIRST).map((s) => <McpRow key={s.name} server={s} />)}
                {account.length > FIRST ? (
                  <button className="mcp-more" aria-expanded={all} onClick={() => setAll(!all)}>
                    <Text size="footnote" tone="accent">{all ? tr('Show less') : fill(tr('+ {count} more'), { count: String(hidden) })}</Text>
                  </button>
                ) : null}
              </>
            )}
        </Group>
        {shared.length > 0 ? <Group title="From shared setup">{shared.map((s) => <McpRow key={s.name} server={s} />)}</Group> : null}
        <HStack gap={6} align="center" className={loading ? 'mcp-footer loading' : 'mcp-footer'}>
          <Text size="caption" tone="tertiary">{fill(tr('Checked {time}'), { time: checkedAgo(mcp.checkedAt, locale) })} ·</Text>
          {refreshButton}
          {failed ? <Text size="caption" tone="danger">{tr("Couldn't load this login's connectors.")}</Text> : null}
        </HStack>
      </VStack>
    )
  }
  return (
    <CardSection
      title="MCP servers"
      accessory={<ChoicePicker selection={profile} options={loginOptions(backend, tr)} onChange={(id) => { setAll(false); onProfile(id) }} fill="var(--field)" />}
    >
      {content}
    </CardSection>
  )
}
