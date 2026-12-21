import { Action } from '../../components/Primitives'
import { useState } from 'react'
import type { Backend } from '@shared/models'
import { fill } from '@shared/fill'
import { CardSection, ChoicePicker } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useIntlLocale, useTr } from '../../lib/use-language'
import type { AgentMcp, AgentMcpServer } from '../../store/bot-store'
import { loginOptions, stateMeta } from './mcp-helpers'
import './marketplace.css'

/** Account rows shown before "Show all". */
const FIRST = 4

function checkedAgo(at: number, locale: string) {
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000))
  const format = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' })
  return minutes < 60 ? format.format(-minutes, 'minute') : minutes < 1440 ? format.format(-Math.round(minutes / 60), 'hour') : format.format(-Math.round(minutes / 1440), 'day')
}

function McpRow({ server }: { server: AgentMcpServer }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const { label, tone } = stateMeta(server.state)
  const body = (
    <HStack gap={10} align="center">
      <VStack gap={1} grow shrink>
        <Text size="subheadline" truncate>{server.name}</Text>
        {server.detail ? <Text size="caption" tone="tertiary" truncate>{server.detail}</Text> : null}
      </VStack>
      <Text size="footnote" tone={tone}>{tr(label)}</Text>
    </HStack>
  )
  // Only a server with a reason opens: its why shows on click.
  if (!server.reason) return <div className="mcp-row tw:flex tw:flex-col tw:gap-1">{body}</div>
  return (
    <div className="mcp-row tw:flex tw:flex-col tw:gap-1">
      <Action className="mcp-row-button tw:text-start tw:cursor-pointer tw:w-full" aria-expanded={open} onClick={() => setOpen(!open)}>{body}</Action>
      {open ? <Text size="caption" tone="secondary" className="mcp-reason tw:whitespace-pre-wrap fade-in">{server.reason}</Text> : null}
    </div>
  )
}

function Skeleton() {
  return (
    <VStack gap={10} className="mcp-skeleton tw:[&_.skeleton-title]:block" aria-label="Loading">
      {[0, 1, 2].map((i) => (
        <VStack key={i} gap={5} className="skeleton">
          <span className="skeleton-title tw:[background:var(--bubble-agent)] tw:w-30 tw:h-3 tw:[border-radius:var(--radius-xs)]" />
          <span className="skeleton-subtitle tw:[background:var(--bubble-agent)] tw:w-47.5 tw:h-2.5 tw:[border-radius:5px]" />
        </VStack>
      ))}
    </VStack>
  )
}

/** What the card shows for one group of servers; the account group may be the sign-in hint or the empty line instead. */
function Group({ title, children }: { title: string; children: React.ReactNode }) {
  const tr = useTr()
  return (
    <VStack gap={8} className="mcp-group tw:py-0.5">
      <Text size="caption" weight="semibold" tone="secondary">{tr(title)}</Text>
      {children}
    </VStack>
  )
}

function AccountServers({ title, servers, signedIn, all, onToggleAll }: {
  title: string
  servers: AgentMcpServer[]
  signedIn: boolean
  all: boolean
  onToggleAll: () => void
}) {
  const tr = useTr()
  const hidden = all ? 0 : Math.max(0, servers.length - FIRST)
  return (
    <Group title={title}>
      {!signedIn ? <Text size="footnote" tone="tertiary">{tr("Sign in to see this login's connectors")}</Text>
        : servers.length === 0 ? <Text size="footnote" tone="tertiary">{tr('No account connectors on this login')}</Text>
        : (
          <>
            {servers.slice(0, all ? servers.length : FIRST).map((s, i) => <McpRow key={`${s.group}/${s.name}/${i}`} server={s} />)}
            {servers.length > FIRST ? (
              <Action className="mcp-more tw:text-start tw:cursor-pointer" aria-expanded={all} onClick={onToggleAll}>
                <Text size="footnote" tone="accent">{all ? tr('Show less') : fill(tr('+ {count} more'), { count: String(hidden) })}</Text>
              </Action>
            ) : null}
          </>
        )}
    </Group>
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

  const refreshButton = (
    <Action className="mcp-refresh tw:text-start tw:cursor-pointer" onClick={refresh} disabled={loading}>
      <Text size="caption" tone="accent">{tr('Refresh')}</Text>
    </Action>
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
        <AccountServers title={accountTitle} servers={account} signedIn={signedIn} all={all} onToggleAll={() => setAll(!all)} />
        {shared.length > 0 ? <Group title="From shared setup">{shared.map((s, i) => <McpRow key={`${s.group}/${s.name}/${i}`} server={s} />)}</Group> : null}
        <HStack gap={6} align="center" className={loading ? 'mcp-footer tw:[&.loading]:opacity-60 loading' : 'mcp-footer tw:[&.loading]:opacity-60'}>
          {mcp.checkedAt > 0 ? <Text size="caption" tone="tertiary">{fill(tr('Checked {time}'), { time: checkedAgo(mcp.checkedAt, locale) })} ·</Text> : null}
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
