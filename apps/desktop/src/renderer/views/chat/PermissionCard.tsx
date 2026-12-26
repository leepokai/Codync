import { Action } from '../../components/Primitives'
import { useLayoutEffect, useRef, useState } from 'react'
import type { Entry, EntryData, FileDiff, NetworkRequest, PermissionOption } from '@shared/models'
import { Reveal, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import './permission-card.css'
import { useTr } from '../../lib/use-language'
import { trNow } from '../../lib/tr-now.ts'
import { fill } from '@shared/fill'
import { grantOptionLabel, isGrantRequest, isNetworkRequest, networkTitle, permissionOptionLabel, permissionOutcomeLabel, requestIcon, requestName, requestSays } from './requests'
import { OptionBadge } from './DecisionCard'
import { ToolMark } from './ToolMark'
import { runMark, toolComputer, toolTitle } from './tool-labels'
import { useRequestLineOverflow } from './use-request-line-overflow'

/** What the agent wants, from the tool's kind (also the notch island's headline). */
export const permissionHeadline = (toolKind?: string) => {
  switch (toolKind) {
    case 'execute':
      return trNow('Wants to run a command')
    case 'edit':
    case 'delete':
    case 'move':
      return trNow('Wants to change files')
    case 'fetch':
      return trNow('Wants to access the web')
    case 'read':
    case 'search':
      return trNow('Wants to read files')
    default:
      return trNow('Wants to use a tool')
  }
}

const rank: Record<string, number> = { allow_once: 0, allow_conversation: 1, allow_always: 2, reject_once: 3, reject_always: 4 }

/** Allow before deny, once before always. */
export const sortedOptions = (options: PermissionOption[]) => [...options].sort((a, b) => (rank[a.kind] ?? 9) - (rank[b.kind] ?? 9))

/** How a request reads: the host's sentence for an MCP tool, else its own title as `requestName` reads it. */
function requestWords(d: EntryData, tr: (s: string) => string): { name: string; source: string | null; literal: boolean } {
  const title = networkTitle(d, tr) ?? toolTitle(d, tr)
  return title ? { name: title, source: null, literal: false } : requestName(d.title ?? '')
}

/** Under what came to the chat from elsewhere: a thread's approval or choice card, file or artifact says it is the bot's
 * work, and which task; a choice card from a conversation says whom that is with. Nothing for the chat's own. */

export function ThreadLine({ entry }: { entry: Entry }) {
  const tr = useTr()
  const { thread, page } = entry.data
  const from = thread ? `${tr('Work')} · ${thread.title}` : page?.name ? `${tr('Conversation')} · ${page.name}` : null
  return from ? <Text as="div" size="caption" tone="tertiary" truncate className="thread-line">{from}</Text> : null
}

/**
 * An approval in the chat. While it waits: what the agent wants and where it runs, the whole request (its command, each
 * file's change, its arguments), then the answers in a row (allowing first, refusing last and quiet). Once it is settled it folds
 * to one line, the request and how it ended, which opens to where it ran and what it asked with (no card: there is
 * nothing left to answer); several in a row that ended alike fold into one line of their own (`RequestRun`).
 */
export function PermissionCard({ entry, hostName, answering, respond, result }: {
  entry: Entry
  hostName: string
  answering: string | null
  respond: (option: string | null) => void
  /** Once allowed: the tool entry of the call it asked for, with what it returned. */
  result?: EntryData
}) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const d = entry.data
  const pending = d.status === 'pending'
  const { params, text } = requestSays(d, tr)
  const options = sortedOptions(d.options ?? [])
  const cwd = d.cwd ? ` · ${d.cwd.split('/').filter(Boolean).pop() ?? d.cwd}` : ''
  // A remote tool runs on the computer it names, not this one.
  const remote = toolComputer(d)
  const where = fill(tr('Runs on {name}{path}'), remote ? { name: remote, path: '' } : { name: hostName, path: cwd })
  // Settled, there is nothing to answer: no card, one line that opens to where it ran and what it asked with.
  if (!pending) {
    return (
      <div className="agent-inset">
        <RequestLine data={d} end={outcome(entry)} expanded={open} onClick={() => setOpen((o) => !o)} />
        <Reveal show={open}>
          <VStack gap={6} className="request-detail">
            <Text size="caption" tone="tertiary">{where}</Text>
            {d.command ? <CodeBox text={d.command} /> : null}
            {params ? <ParamRows params={params} /> : null}
            {text ? <CodeBox text={text} /> : null}
            {(d.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
            {result?.output || result?.diffs?.length ? (
              <VStack gap={6}>
                <Text size="caption" weight="medium" tone="secondary">{tr('Output')}</Text>
                {(result.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
                {result.output ? <CodeBox text={result.output} /> : null}
              </VStack>
            ) : null}
          </VStack>
        </Reveal>
      </div>
    )
  }
  if (isGrantRequest(d)) return <GrantCard entry={entry} answering={answering} respond={respond} />
  if (isNetworkRequest(d)) return <NetworkCard entry={entry} network={d.network} hostName={hostName} answering={answering} respond={respond} />
  const { name, source, literal } = requestWords(d, tr)
  const command = d.command || null
  return (
    <div className="agent-inset">
      <VStack gap={12} className="permission-card approval-card">
        <VStack gap={8}>
          {/* What asks (its kind, or the server a tool comes from), then the request itself, then where it runs. */}
          <HStack gap={6}>
            <ToolMark data={d} size={12} fallback={requestIcon(d.toolKind, d.title)} />
            <Text size="caption" tone="secondary" truncate={source !== null} grow>{source ?? permissionHeadline(d.toolKind)}</Text>
          </HStack>
          <VStack gap={2}>
            {/* The command itself, below, says more than a title that repeats it. */}
            {name && name !== command?.trim() ? (
              <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title selectable" mono={literal && !command}>{name}</Text>
            ) : null}
            <Text size="caption" tone="tertiary">{where}</Text>
            <ThreadLine entry={entry} />
          </VStack>
          {/* The whole request, nothing behind a click: it is what the answer is about. */}
          {command ? <CodeBox text={command} /> : null}
          {(d.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
          {params ? <WholeBox><ParamRows params={params} /></WholeBox> : null}
          {text ? <CodeBox text={text} /> : null}
          {d.note ? <Text as="div" size="subheadline" tone="text" className="permission-card-note">{tr(d.note)}</Text> : null}
        </VStack>
        {/* The answers as the choice card's numbered rows: allow before deny, once before always. */}
        <AnswerRows options={options} answering={answering} respond={respond} label={(o) => permissionOptionLabel(o, tr)} />
      </VStack>
    </div>
  )
}

/**
 * Another computer's bot asking to use this computer (a `remoteGrant` stored action): who asks for what, a line for
 * what each grant gives, then Allow and Decline. Nothing is granted until someone answers here.
 */
function GrantCard({ entry, answering, respond }: { entry: Entry; answering: string | null; respond: (option: string | null) => void }) {
  const tr = useTr()
  const d = entry.data
  return (
    <div className="agent-inset">
      <VStack gap={12} className="permission-card approval-card">
        <VStack gap={8}>
          <HStack gap={6}>
            <Icon name="desktopcomputer" size={12} color="var(--secondary)" />
            <Text size="caption" tone="secondary" grow>{tr('Other computers')}</Text>
          </HStack>
          <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title">{tr(d.title ?? '')}</Text>
          {d.detail ? <Text as="div" size="caption" tone="secondary" className="selectable grant-card-lines">{tr(d.detail)}</Text> : null}
        </VStack>
        <AnswerRows options={sortedOptions(d.options ?? [])} answering={answering} respond={respond} label={(o) => grantOptionLabel(o, tr)} />
      </VStack>
    </div>
  )
}

/** The bot's sandbox asking about a domain that isn't on its allowlist: the connection waits for the answer. */
function NetworkCard({ entry, network, hostName, answering, respond }: {
  entry: Entry
  network: NetworkRequest
  hostName: string
  answering: string | null
  respond: (option: string | null) => void
}) {
  const tr = useTr()
  return (
    <div className="agent-inset">
      <VStack gap={12} className="permission-card approval-card">
        <VStack gap={8}>
          <HStack gap={6}>
            <Icon name="globe" size={12} color="var(--secondary)" />
            <Text size="caption" tone="secondary" grow>{tr('Sandbox')}</Text>
          </HStack>
          <VStack gap={2}>
            <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title">
              {fill(tr('{name} wants to connect to {host}'), { name: network.bot, host: network.host })}
            </Text>
            <Text size="caption" tone="tertiary">{`${hostName} · ${tr('Not on its allowlist')}`}</Text>
            <ThreadLine entry={entry} />
          </VStack>
        </VStack>
        <AnswerRows options={sortedOptions(entry.data.options ?? [])} answering={answering} respond={respond} label={(o) => permissionOptionLabel(o, tr)} />
      </VStack>
    </div>
  )
}

/** An approval's answers as the choice card's numbered rows; the one being sent spins, the others dim. */
function AnswerRows({ options, answering, respond, label }: {
  options: PermissionOption[]
  answering: string | null
  respond: (option: string | null) => void
  label: (o: PermissionOption) => string
}) {
  return (
    <VStack gap={2} className="decision-options">
      {options.map((o, i) => (
        <Action
          key={o.optionId}
          className={answering === null || answering === o.optionId ? 'decision-option approval-answer' : 'decision-option approval-answer dimmed'}
          disabled={answering !== null}
          onClick={() => respond(o.optionId)}
        >
          <OptionBadge>{answering === o.optionId ? <Spinner size={12} /> : i + 1}</OptionBadge>
          <Text size="body" tone="text" grow className="decision-option-label">{label(o)}</Text>
        </Action>
      ))}
    </VStack>
  )
}

/** Arguments as a quiet two-column list: the name, then its value. */
export function ParamRows({ params }: { params: [string, string][] }) {
  return (
    <dl className="param-rows">
      {params.map(([k, v], i) => (
        <div key={i} className="param-row">
          <Text as="div" size="caption" tone="tertiary" truncate className="param-row-name">{k}</Text>
          <Text as="div" size="caption" mono tone="secondary" className="selectable param-row-value">{v}</Text>
        </div>
      ))}
    </dl>
  )
}

function outcome(entry: Entry) {
  const d = entry.data
  return permissionOutcomeLabel(d.status, d.selected ?? undefined, d.options, trNow, d.askedAgain === true)
}

/** Text in a well as tall as it needs, up to a limit past which it scrolls and says so: whatever it holds can be read. */
function WholeBox({ children }: { children: React.ReactNode }) {
  const tr = useTr()
  const ref = useRef<HTMLDivElement>(null)
  const [scrolls, setScrolls] = useState(false)
  // Before it is drawn, so its row doesn't grow under the reader.
  useLayoutEffect(() => {
    const box = ref.current
    if (!box) return
    const measure = () => setScrolls(box.scrollHeight > box.clientHeight + 1)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(box)
    for (const child of box.children) observer.observe(child)
    return () => observer.disconnect()
  }, [])
  return (
    <div className="whole-box">
      <div ref={ref} className="whole-box-scroll" tabIndex={scrolls ? 0 : undefined}>{children}</div>
      {scrolls ? <Text as="div" size="caption" tone="tertiary" className="whole-box-more">{tr('Scroll to see all of it')}</Text> : null}
    </div>
  )
}

/** A command, or what a call returned: wrapped, never cut. */
export function CodeBox({ text }: { text: string }) {
  return <WholeBox><pre className="selectable code-box-text">{text}</pre></WholeBox>
}

/** One file's change: its path and line counts over the whole colored patch. */
export function DiffView({ diff }: { diff: FileDiff }) {
  return (
    <VStack gap={4}>
      <HStack gap={6} className="diff-header">
        <Icon name={diff.isNew ? 'doc.badge.plus' : 'doc.text'} size={10} />
        <Text grow className="diff-path selectable">{diff.path}</Text>
        <Text tone="added">+{diff.added}</Text>
        <Text tone="removed">−{diff.removed}</Text>
      </HStack>
      <WholeBox>
        <div className="code-box-text selectable">
          {diff.patch.replace(/\n$/, '').split('\n').map((line, i) => (
            <Text as="div" key={i} tone={line.startsWith('+') ? 'added' : line.startsWith('-') ? 'removed' : 'secondary'} className="diff-line">
              {line || ' '}
            </Text>
          ))}
        </div>
      </WholeBox>
    </VStack>
  )
}

/** How a request ended, after its name: the agent's words for an answer may be long and give way as the name does, this
 * app's own show whole. */
function Outcome({ data, children }: { data: EntryData; children: string }) {
  const agents = data.options?.some((o) => o.name?.trim() === children)
  return <Text size="caption" tone="tertiary" truncate={agents || 'whole'} className="request-line-end">{children}</Text>
}

/** A settled request as one quiet line: what kind it is, what it did (where it comes from in its tip), how it ended. */
function RequestLine({ data, end, expanded, onClick }: { data: EntryData; end: string; expanded: boolean; onClick: () => void }) {
  const tr = useTr()
  const { name, source, literal } = requestWords(data, tr)
  const ref = useRequestLineOverflow('single', end)
  return (
    <Action ref={ref} className="request-line" aria-expanded={expanded} title={source ?? undefined} onClick={onClick}>
      <ToolMark data={data} size={12} fallback={requestIcon(data.toolKind, data.title)} />
      <Text size="subheadline" mono={literal} tone="secondary" truncate>{name}</Text>
      <Outcome data={data}>{end}</Outcome>
      <span className={`disclosure-chevron${expanded ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
    </Action>
  )
}

/**
 * Approvals in a row that ended alike, as one line: what they did, in a sentence of their names, how many and how they
 * ended, with each one's own line under it on demand (`row` draws it, the chat's live card).
 */
export function RequestRun({ entries, row }: { entries: Entry[]; row: (entry: Entry) => React.ReactNode }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const mark = runMark(entries)
  const icons = new Set(entries.map((e) => requestIcon(e.data.toolKind, e.data.title)))
  const names = [...new Set(entries.map((e) => requestWords(e.data, tr).name))]
  const end = outcome(entries[0])
  const ref = useRequestLineOverflow('grouped', end)
  return (
    <div className="agent-inset">
      <Action ref={ref} className="request-line" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {mark ? <ToolMark data={mark} size={12} fallback="terminal" /> : <Icon name={icons.size === 1 ? [...icons][0] : 'terminal'} size={12} color="var(--secondary)" />}
        <Text size="subheadline" tone="secondary" truncate title={fill(tr('{count} tool requests'), { count: String(entries.length) })}>{names.join(', ')}</Text>
        <Text size="subheadline" tone="tertiary">{`· ${entries.length}`}</Text>
        <Outcome data={entries[0].data}>{end}</Outcome>
        <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
      </Action>
      <Reveal show={open}>
        <div className="request-run-list">{entries.map((e) => <div key={e.id}>{row(e)}</div>)}</div>
      </Reveal>
    </div>
  )
}

