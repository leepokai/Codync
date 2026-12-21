import { Action } from '../../components/Primitives'
import { useState } from 'react'
import type { Entry, EntryData, FileDiff, NetworkRequest, PermissionOption } from '@shared/models'
import { Reveal, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import './permission-card.css'
import { useTr } from '../../lib/use-language'
import { trNow } from '../../lib/tr-now.ts'
import { fill } from '@shared/fill'
import { grantOptionLabel, isGrantRequest, isNetworkRequest, networkTitle, permissionOptionLabel, permissionOutcomeLabel, requestDetail, requestIcon, requestName, requestParams } from './requests'
import { OptionBadge } from './DecisionCard'
import { ToolMark } from './ToolMark'
import { runMark, toolComputer, toolParams, toolTitle } from './tool-labels'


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

/** Under what a thread put in the chat (its approval or choice card, a file, an artifact): that it comes from the bot's
 * work, and which task. Nothing for the chat's own. */

export function ThreadLine({ entry }: { entry: Entry }) {
  const tr = useTr()
  const thread = entry.data.thread
  return thread ? <Text as="div" size="caption" tone="tertiary" truncate className="thread-line">{tr('Work')} · {thread.title}</Text> : null
}


/**
 * An approval in the chat. While it waits: what the agent wants and where it runs, the request itself in a well, its
 * details on demand, then the answers in a row (allowing first, refusing last and quiet). Once it is settled it folds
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
  const [expanded, setExpanded] = useState(false)
  const [open, setOpen] = useState(false)
  const d = entry.data
  const pending = d.status === 'pending'
  const detail = requestDetail(d.detail)
  const options = sortedOptions(d.options ?? [])
  const cwd = d.cwd ? ` · ${d.cwd.split('/').filter(Boolean).pop() ?? d.cwd}` : ''
  // A remote tool runs on the computer it names, not this one.
  const remote = toolComputer(d)
  const where = fill(tr('Runs on {name}{path}'), remote ? { name: remote, path: '' } : { name: hostName, path: cwd })
  const settledParams = toolParams(d) ?? requestParams(detail)
  // Settled, there is nothing to answer: no card, one line that opens to where it ran and what it asked with.
  if (!pending) {
    return (
      <div className="agent-inset tw:pr-10">
        <RequestLine data={d} end={outcome(entry)} expanded={open} onClick={() => setOpen((o) => !o)} />
        <Reveal show={open}>
          <VStack gap={6} className="request-detail tw:[padding:2px_0_6px_20px]">
            <Text size="caption" tone="tertiary">{where}</Text>
            {d.command ? <CodeBox text={d.command} /> : null}
            {settledParams ? <ParamRows params={settledParams} clamp={false} /> : detail ? <CodeBox text={detail.slice(0, 2000)} /> : null}
            {(d.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
            {result?.output || result?.diffs?.length ? (
              <VStack gap={6}>
                <Text size="caption" weight="medium" tone="secondary">{tr('Output')}</Text>
                {(result.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
                {result.output ? <CodeBox text={result.output.slice(0, 4000)} /> : null}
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
  const params = toolParams(d) ?? requestParams(detail)
  const shownParams = expanded ? params : params?.slice(0, 4)
  // Rows past the first four: counted on Details while folded, and Details stays so they fold back.
  const extraParams = Math.max(0, (params?.length ?? 0) - 4)
  const hiddenParams = expanded ? 0 : extraParams
  // Anything params rows don't already show sits behind Details.
  const command = d.command && d.command !== name ? d.command : null
  const hasMore = !!command || (!params && !!detail) || !!d.diffs?.length || extraParams > 0
  return (
    <div className="agent-inset tw:pr-10">
      <VStack gap={12} className="permission-card tw:[width:fit-content] tw:[min-width:min(100%,_300px)] tw:[max-width:min(100%,_420px)] tw:p-3.5 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-xl)] tw:[&.decision-card]:w-full tw:[&.approval-card]:w-full approval-card tw:[&_.permission-card-title.selectable]:mt-1 tw:[&_.permission-card-title.selectable]:py-2 tw:[&_.permission-card-title.selectable]:px-2.5 tw:[&_.permission-card-title.selectable]:[line-height:1.45] tw:[&_.permission-card-title.selectable]:[border-radius:var(--radius-s)] tw:[&_.permission-card-title.selectable]:bg-field tw:[&_.permission-card-title]:wrap-anywhere">
        <VStack gap={8}>
          {/* What asks (its kind, or the server a tool comes from), then the request itself, then where it runs. */}
          <HStack gap={6}>
            <ToolMark data={d} size={12} fallback={requestIcon(d.toolKind, d.title)} />
            <Text size="caption" tone="secondary" truncate grow>{source ?? permissionHeadline(d.toolKind)}</Text>
          </HStack>
          <VStack gap={2}>
            {literal ? (
              <Text as="div" size="subheadline" mono tone="secondary" lines={expanded ? undefined : 3} className="selectable permission-card-title tw:wrap-anywhere">{name}</Text>
            ) : (
              <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title tw:wrap-anywhere">{name}</Text>
            )}
            <HStack gap={8} className="approval-card-meta tw:min-w-0">
              <Text size="caption" tone="tertiary" truncate grow>{where}</Text>
              {hasMore ? (
                <Action className="approval-card-details tw:flex-none tw:inline-flex tw:items-center tw:gap-1 tw:[margin:-3px_-6px] tw:[padding:3px_6px] tw:[border-radius:var(--radius-xs)] tw:[transition:background-color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.06)] tw:[&:focus:not(:focus-visible)]:outline-none" aria-expanded={expanded} onClick={() => setExpanded((e) => !e)}>
                  <Text size="caption" weight="medium" tone="secondary">{hiddenParams > 0 ? `${tr('Details')} · ${hiddenParams}` : tr('Details')}</Text>
                  <span className={`disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)] tw:[&.open]:[transform:rotate(90deg)] ${expanded ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
                </Action>
              ) : null}
            </HStack>
            <ThreadLine entry={entry} />
          </VStack>
          {shownParams?.length ? <ParamRows params={shownParams} clamp={!expanded} /> : null}
        </VStack>
        <Reveal show={expanded && (!!command || (!params && !!detail) || !!d.diffs?.length)}>
          <VStack gap={8}>
            {command ? <CodeBox text={command} /> : null}
            {!params && detail ? <CodeBox text={detail.slice(0, 2000)} /> : null}
            {(d.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
          </VStack>
        </Reveal>
        {/* The answers as the choice card's numbered rows: allow before deny, once before always. */}
        <AnswerRows options={options} answering={answering} respond={respond} label={(o) => permissionOptionLabel(o, trNow)} />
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
    <div className="agent-inset tw:pr-10">
      <VStack gap={12} className="permission-card tw:[width:fit-content] tw:[min-width:min(100%,_300px)] tw:[max-width:min(100%,_420px)] tw:p-3.5 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-xl)] tw:[&.decision-card]:w-full tw:[&.approval-card]:w-full approval-card tw:[&_.permission-card-title.selectable]:mt-1 tw:[&_.permission-card-title.selectable]:py-2 tw:[&_.permission-card-title.selectable]:px-2.5 tw:[&_.permission-card-title.selectable]:[line-height:1.45] tw:[&_.permission-card-title.selectable]:[border-radius:var(--radius-s)] tw:[&_.permission-card-title.selectable]:bg-field tw:[&_.permission-card-title]:wrap-anywhere">
        <VStack gap={8}>
          <HStack gap={6}>
            <Icon name="desktopcomputer" size={12} color="var(--secondary)" />
            <Text size="caption" tone="secondary" truncate grow>{tr('Other computers')}</Text>
          </HStack>
          <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title tw:wrap-anywhere">{d.title ?? ''}</Text>
          {d.detail ? <Text as="div" size="caption" tone="secondary" className="selectable grant-card-lines tw:whitespace-pre-line">{d.detail}</Text> : null}
        </VStack>
        <AnswerRows options={sortedOptions(d.options ?? [])} answering={answering} respond={respond} label={(o) => grantOptionLabel(o, trNow)} />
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
    <div className="agent-inset tw:pr-10">
      <VStack gap={12} className="permission-card tw:[width:fit-content] tw:[min-width:min(100%,_300px)] tw:[max-width:min(100%,_420px)] tw:p-3.5 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-xl)] tw:[&.decision-card]:w-full tw:[&.approval-card]:w-full approval-card tw:[&_.permission-card-title.selectable]:mt-1 tw:[&_.permission-card-title.selectable]:py-2 tw:[&_.permission-card-title.selectable]:px-2.5 tw:[&_.permission-card-title.selectable]:[line-height:1.45] tw:[&_.permission-card-title.selectable]:[border-radius:var(--radius-s)] tw:[&_.permission-card-title.selectable]:bg-field tw:[&_.permission-card-title]:wrap-anywhere">
        <VStack gap={8}>
          <HStack gap={6}>
            <Icon name="globe" size={12} color="var(--secondary)" />
            <Text size="caption" tone="secondary" truncate grow>{tr('Sandbox')}</Text>
          </HStack>
          <VStack gap={2}>
            <Text as="div" size="body" weight="medium" tone="text" className="permission-card-title tw:wrap-anywhere">
              {fill(tr('{name} wants to connect to {host}'), { name: network.bot, host: network.host })}
            </Text>
            <Text size="caption" tone="tertiary">{`${hostName} · ${tr('Not on its allowlist')}`}</Text>
            <ThreadLine entry={entry} />
          </VStack>
        </VStack>
        <AnswerRows options={sortedOptions(entry.data.options ?? [])} answering={answering} respond={respond} label={(o) => permissionOptionLabel(o, trNow)} />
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
    <VStack gap={2} className="decision-options tw:[margin-inline:-8px]">
      {options.map((o, i) => (
        <Action
          key={o.optionId}
          className={answering === null || answering === o.optionId ? 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40 approval-answer' : 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40 approval-answer dimmed'}
          disabled={answering !== null}
          onClick={() => respond(o.optionId)}
        >
          <OptionBadge>{answering === o.optionId ? <Spinner size={12} /> : i + 1}</OptionBadge>
          <Text size="body" tone="text" className="decision-option-label tw:flex-1 tw:min-w-0 tw:wrap-anywhere">{label(o)}</Text>
        </Action>
      ))}
    </VStack>
  )
}

/** Arguments as a quiet two-column list: the name, then its value (clamped to a few lines until opened). */
export function ParamRows({ params, clamp }: { params: [string, string][]; clamp: boolean }) {
  return (
    <dl className="param-rows tw:grid tw:[grid-template-columns:minmax(0,_max-content)_minmax(0,_1fr)] tw:gap-x-3 tw:gap-y-1 tw:m-0">
      {params.map(([k, v]) => (
        <div key={k} className="param-row tw:contents">
          <Text as="div" size="caption" tone="tertiary" truncate className="param-row-name tw:max-w-35">{k}</Text>
          <Text as="div" size="caption" mono tone="secondary" lines={clamp ? 3 : undefined} className="selectable param-row-value tw:wrap-anywhere tw:whitespace-pre-wrap">{v}</Text>
        </div>
      ))}
    </dl>
  )
}

function outcome(entry: Entry) {
  const d = entry.data
  return permissionOutcomeLabel(d.status, d.selected ?? undefined, d.options, trNow, d.askedAgain === true)
}

export function CodeBox({ text }: { text: string }) {
  return (
    <div className="code-box tw:[background:var(--code-background)] tw:[border-radius:8px] tw:overflow-auto tw:max-h-60 tw:[&.diff-box]:max-h-65">
      <pre className="selectable code-box-text tw:m-0 tw:p-2 tw:[font-family:var(--mono)] tw:[font-size:calc(10px_*_var(--scale))] tw:text-text tw:[width:max-content]">{text}</pre>
    </div>
  )
}

export function DiffView({ diff }: { diff: FileDiff }) {
  const lines = diff.patch.split('\n').slice(0, 80)
  return (
    <VStack gap={4}>
      <HStack gap={6} className="diff-header tw:[font-family:var(--mono)] tw:[font-size:var(--text-caption)] tw:text-secondary">
        <Icon name={diff.isNew ? 'doc.badge.plus' : 'doc.text'} size={10} />
        <Text truncate grow>{diff.path.split('/').pop()}</Text>
        <Text tone="added">+{diff.added}</Text>
        <Text tone="removed">−{diff.removed}</Text>
      </HStack>
      <div className="code-box tw:[background:var(--code-background)] tw:[border-radius:8px] tw:overflow-auto tw:max-h-60 tw:[&.diff-box]:max-h-65 diff-box">
        <div className="code-box-text tw:m-0 tw:p-2 tw:[font-family:var(--mono)] tw:[font-size:calc(10px_*_var(--scale))] tw:text-text tw:[width:max-content]">
          {lines.map((line, i) => (
            <Text as="div" key={i} tone={line.startsWith('+') ? 'added' : line.startsWith('-') ? 'removed' : 'secondary'} className="diff-line tw:whitespace-pre">
              {line || ' '}
            </Text>
          ))}
        </div>
      </div>
    </VStack>
  )
}

/** A settled request as one quiet line: what kind it is, what it did (where it comes from in its tip), how it ended. */
function RequestLine({ data, end, expanded, onClick }: { data: EntryData; end: string; expanded: boolean; onClick: () => void }) {
  const tr = useTr()
  const { name, source, literal } = requestWords(data, tr)
  return (
    <Action className="request-line tw:flex tw:items-center tw:gap-2 tw:[width:fit-content] tw:[max-width:calc(100%_+_16px)] tw:min-h-7 tw:[margin-inline:-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&_>_*]:flex-none tw:[&_>_.truncate]:[flex:0_1_auto] tw:[&_>_.truncate]:min-w-0 tw:[&:focus:not(:focus-visible)]:outline-none" aria-expanded={expanded} title={source ?? undefined} onClick={onClick}>
      <ToolMark data={data} size={12} fallback={requestIcon(data.toolKind, data.title)} />
      <Text size="subheadline" mono={literal} tone="secondary" truncate>{name}</Text>
      <Text size="caption" tone="tertiary" className="request-line-end tw:pl-1">{end}</Text>
      <span className={`disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)] tw:[&.open]:[transform:rotate(90deg)] ${expanded ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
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
  return (
    <div className="agent-inset tw:pr-10">
      <Action className="request-line tw:flex tw:items-center tw:gap-2 tw:[width:fit-content] tw:[max-width:calc(100%_+_16px)] tw:min-h-7 tw:[margin-inline:-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:[&_>_*]:flex-none tw:[&_>_.truncate]:[flex:0_1_auto] tw:[&_>_.truncate]:min-w-0 tw:[&:focus:not(:focus-visible)]:outline-none" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {mark ? <ToolMark data={mark} size={12} fallback="terminal" /> : <Icon name={icons.size === 1 ? [...icons][0] : 'terminal'} size={12} color="var(--secondary)" />}
        <Text size="subheadline" tone="secondary" truncate title={fill(tr('{count} tool requests'), { count: String(entries.length) })}>{names.join(', ')}</Text>
        <Text size="subheadline" tone="tertiary">{`· ${entries.length}`}</Text>
        <Text size="caption" tone="tertiary" className="request-line-end tw:pl-1">{outcome(entries[0])}</Text>
        <span className={`disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)] tw:[&.open]:[transform:rotate(90deg)] ${open ? ' open' : ''}`}><Icon name="chevron.right" size={8} weight="semibold" /></span>
      </Action>
      <Reveal show={open}>
        <div className="request-run-list tw:[padding:2px_0_0_20px] tw:[&_.chat-row]:pt-0 tw:[&_.chat-row.group-start]:pt-0 tw:[&_.request-line]:min-h-6 tw:[&_.request-line]:py-0.5 tw:[&_.agent-inset]:pr-0 tw:[&_.request-line-end]:hidden">{entries.map((e) => <div key={e.id}>{row(e)}</div>)}</div>
      </Reveal>
    </div>
  )
}

