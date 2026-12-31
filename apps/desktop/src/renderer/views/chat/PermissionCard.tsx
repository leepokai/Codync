import { Action } from '../../components/Primitives'
import { useLayoutEffect, useRef, useState } from 'react'
import type { Entry, EntryData, FileDiff, NetworkRequest, PermissionOption } from '@shared/models'
import { IconButton, Reveal, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import './permission-card.css'
import { useTr } from '../../lib/use-language'
import { trNow } from '../../lib/tr-now.ts'
import { fill } from '@shared/fill'
import {
  STATE_WORDS, grantOptionLabel, isGrantRequest, isNetworkRequest, permissionOptionLabel, requestEnding, requestIcon, requestLine, requestName, requestSays,
  requestState, runWords, type RequestState,
} from './requests'
import type { ApprovalRow } from '@shared/analytics'
import { analytics } from '../../store/analytics'
import { relativeTime } from './chat-items'
import { OptionBadge } from './DecisionCard'
import { ToolMark } from './ToolMark'
import { runMark, toolComputer } from './tool-labels'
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
 * file's change, its arguments), then the answers in a row (allowing first, refusing last and quiet). Once it is settled
 * there is nothing left to answer: no card, one line (`SettledRequest`), and neighbours fold into one of their own
 * (`RequestRun`).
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
  const d = entry.data
  const pending = d.status === 'pending'
  const { params, text } = requestSays(d, tr)
  const options = sortedOptions(d.options ?? [])
  const cwd = d.cwd ? ` · ${d.cwd.split('/').filter(Boolean).pop() ?? d.cwd}` : ''
  // A remote tool runs on the computer it names, not this one.
  const remote = toolComputer(d)
  const where = fill(tr('Runs on {name}{path}'), remote ? { name: remote, path: '' } : { name: hostName, path: cwd })
  if (!pending) return <SettledRequest entry={entry} hostName={hostName} result={result} />
  if (isGrantRequest(d)) return <GrantCard entry={entry} answering={answering} respond={respond} />
  if (isNetworkRequest(d)) return <NetworkCard entry={entry} network={d.network} hostName={hostName} answering={answering} respond={respond} />
  // The agent's own title: its sentence for what it asks (`summary`) is a note under the request itself.
  const own = requestName(d.title ?? '')
  const name = d.tool ? tr(d.tool.title) : own.name
  const { source, literal } = d.tool ? { source: null, literal: false } : own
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
          {d.summary?.kind === 'note' ? <Text as="div" size="caption" tone="secondary" className="selectable">{fill(tr('Agent’s note: {note}'), { note: d.summary.text })}</Text> : null}
          {d.note ? <Text as="div" size="subheadline" tone="text" className="permission-card-note">{tr(d.note)}</Text> : null}
        </VStack>
        {/* The answers as the choice card's numbered rows: allow before deny, once before always. */}
        <AnswerRows options={options} answering={answering} respond={respond} label={(o) => permissionOptionLabel(o, tr)} />
      </VStack>
    </div>
  )
}

/**
 * Another computer's bot asking to use this computer, or its group asking for a bot here (`isGrantRequest`): who asks for
 * what, a line for what each grant gives, then Allow and Decline. Nothing is granted until someone answers here.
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

/** What a line says beside its words, only when it isn't the usual end: how a request stands out, or a run's counts. */
function LineEnd({ text, state }: { text: string; state: RequestState }) {
  const tone = state === 'failed' ? 'danger' : state === 'denied' || state === 'never' ? 'text' : 'tertiary'
  return <Text size="caption" tone={tone} truncate="whole" className="request-line-end">{text}</Text>
}

/** One quiet line of the chat for what the agent did, which opens in place. */
function RequestLine({ row, words, mark, open, onClick, children }: {
  row: ApprovalRow
  words: { text: string; source?: string | null; code?: boolean }
  mark: React.ReactNode
  open: boolean
  onClick: () => void
  children?: React.ReactNode
}) {
  const ref = useRequestLineOverflow(row, words.text)
  return (
    <Action ref={ref} className="request-line" aria-expanded={open} title={words.source ?? undefined} onClick={onClick}>
      <span className="request-line-mark">{mark}</span>
      <Text size="subheadline" mono={words.code} tone="secondary" truncate className="request-line-words">{words.text}</Text>
      {children}
      <span className={`disclosure-chevron${open ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
    </Action>
  )
}

/** Whether a line of answered requests is open, and what opens or folds it: `count`, how many it stands for. */
function useRequestsOpen(): [boolean, (count: number) => void] {
  const [open, setOpen] = useState(false)
  return [open, (count) => {
    if (!open) analytics.track({ event: 'requests_opened', count })
    setOpen(!open)
  }]
}

/**
 * An answered request: one line that says what it did, and how it ended only when it isn't "allowed once and done". It
 * opens to the command or the change, once, why it failed when it did, then in small words how it was answered, when and
 * where, with what else was asked and returned behind Details.
 */
function SettledRequest({ entry, hostName, result }: { entry: Entry; hostName: string; result?: EntryData }) {
  const tr = useTr()
  const [open, toggle] = useRequestsOpen()
  const [more, setMore] = useState(false)
  const d = entry.data
  const line = requestLine(d, tr)
  const state = requestState(d)
  const { params, text } = requestSays(d, tr)
  const diffs = d.diffs ?? []
  // With no command and no change, its arguments are the request.
  const bare = !d.command && !diffs.length
  const output = result?.output && result.output !== d.error ? result.output : null
  const rest = (!bare && !!(params || text)) || !!output || !!result?.diffs?.length
  const folder = d.cwd?.split('/').filter(Boolean).pop()
  const computer = toolComputer(d)
  const caption = [requestEnding(d, tr), relativeTime.time(entry.createdAt), computer ?? hostName, d.thread?.title ?? folder].filter(Boolean).join(' · ')
  return (
    <div className="agent-inset">
      <RequestLine row="single" words={line} mark={<ToolMark data={d} size={12} fallback={requestIcon(d.toolKind, d.title)} />} open={open} onClick={() => toggle(1)}>
        {computer ? <Text size="subheadline" tone="tertiary">{computer}</Text> : null}
        {diffs.length ? <DiffCounts diffs={diffs} /> : null}
        {state ? <LineEnd text={tr(STATE_WORDS[state])} state={state} /> : null}
      </RequestLine>
      <Reveal show={open}>
        <VStack gap={6} className="request-detail">
          {d.command ? <CopyBox text={d.command} /> : null}
          {diffs.map((diff, i) => <DiffView key={i} diff={diff} />)}
          {bare && params ? <WholeBox><ParamRows params={params} /></WholeBox> : null}
          {bare && text ? <CodeBox text={text} /> : null}
          {/* eslint-disable-next-line interface/text -- what the command itself wrote */}
          {d.error ? <CodeBox text={d.error} /> : null}
          <HStack gap={6} className="request-caption">
            <Text size="caption" tone="tertiary">{caption}</Text>
            {rest ? (
              <Action className="request-more" aria-expanded={more} onClick={() => setMore(!more)}>
                <Text size="caption" weight="medium" tone="secondary">{tr('Details')}</Text>
                <span className={`disclosure-chevron${more ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
              </Action>
            ) : null}
          </HStack>
          <Reveal show={more}>
            <VStack gap={6}>
              {!bare && params ? <WholeBox><ParamRows params={params} /></WholeBox> : null}
              {!bare && text ? <CodeBox text={text} /> : null}
              {output || result?.diffs?.length ? <Text size="caption" weight="medium" tone="secondary">{tr('Output')}</Text> : null}
              {(result?.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
              {output ? <CodeBox text={output} /> : null}
            </VStack>
          </Reveal>
        </VStack>
      </Reveal>
    </div>
  )
}

/** The lines a change adds and removes, on its request's line. */
function DiffCounts({ diffs }: { diffs: FileDiff[] }) {
  const total = (of: 'added' | 'removed') => diffs.reduce((sum, diff) => sum + diff[of], 0)
  return (
    <HStack gap={6} className="request-line-counts">
      <Text size="caption" mono tone="added" truncate="whole">+{total('added')}</Text>
      <Text size="caption" mono tone="removed" truncate="whole">−{total('removed')}</Text>
    </HStack>
  )
}

/** A command to read and copy. */
function CopyBox({ text }: { text: string }) {
  return (
    <div className="copy-box">
      <CodeBox text={text} />
      <IconButton title="Copy command" icon="square.on.square" size={26} iconSize={12} onClick={() => window.codync.app.copy(text)} />
    </div>
  )
}

/** Answered requests with nothing between them, as one line: how many ran and how many ended otherwise, with each one's
 * own line under it on demand (`row` draws it, the chat's live card). */
export function RequestRun({ entries, row }: { entries: Entry[]; row: (entry: Entry) => React.ReactNode }) {
  const tr = useTr()
  const [open, toggle] = useRequestsOpen()
  const mark = runMark(entries)
  const icons = new Set(entries.map((e) => requestIcon(e.data.toolKind, e.data.title)))
  const { title, ends } = runWords(entries, tr)
  return (
    <div className="agent-inset">
      <RequestLine
        row="grouped"
        words={{ text: title }}
        mark={mark ? <ToolMark data={mark} size={12} fallback="terminal" /> : <Icon name={icons.size === 1 ? [...icons][0] : 'terminal'} size={12} color="var(--secondary)" />}
        open={open}
        onClick={() => toggle(entries.length)}
      >
        {ends.map((end) => <LineEnd key={end.state} text={end.text} state={end.state} />)}
      </RequestLine>
      <Reveal show={open}>
        <div className="request-run-list">{entries.map((e) => <div key={e.id}>{row(e)}</div>)}</div>
      </Reveal>
    </div>
  )
}
