import { fill } from '../../../shared/fill.ts'
import type { Entry, EntryData, NetworkRequest, PermissionOption } from '@shared/models'

const nativeName = (name?: string | null) => (typeof name === 'string' ? name.trim() : '')

/**
 * Label for a permission option: the agent's own words for it, since only they say its real scope ("Always allow
 * `create_issue`"); Codync's standard label for its kind only when the agent sent no name.
 */
export function permissionOptionLabel(o: PermissionOption, tr: (s: string) => string): string {
  // Codync's own kind (a network card's): its name is there for apps that don't know it.
  if (o.kind === 'allow_conversation') return tr('Allow for this conversation')
  const name = nativeName(o.name)
  if (name) return name
  switch (o.kind) {
    case 'allow_once':
      return tr('Allow once')
    case 'allow_always':
      return tr('Always allow')
    case 'reject_once':
      return tr('Deny')
    case 'reject_always':
      return tr('Never')
    default:
      return ''
  }
}

/** Whether an approval card is the bot's sandbox asking about a domain that isn't on its allowlist. */
export const isNetworkRequest = (data: EntryData): data is EntryData & { network: NetworkRequest } => typeof data.network?.host === 'string'

/** How a network card reads in a line; null for any other request. */
export const networkTitle = (data: EntryData, tr: (s: string) => string): string | null =>
  isNetworkRequest(data) ? fill(tr('Connect to {host}'), { host: data.network.host }) : null

/** Whether an approval card asks for something that lasts between computers: another one's bot using this computer (a
 * `remoteGrant` stored action), or a bot here taking part in another one's group (`groupJoin`). */
export const isGrantRequest = (data: { actionKind?: string }) => data.actionKind === 'remoteGrant' || data.actionKind === 'groupJoin'

/** Label for an answer on a grant request's card: Allow or Decline (it is a grant, not a call to allow once). */
export const grantOptionLabel = (o: PermissionOption, tr: (s: string) => string): string =>
  tr(o.kind.startsWith('allow') ? 'Allow' : 'Decline')

/** Label for a settled permission card: the chosen option's own name, or Codync's words for its kind when it has none. */
export function permissionOutcomeLabel(
  status: string | undefined,
  selected: string | undefined,
  options: PermissionOption[] | undefined,
  tr: (s: string) => string,
  askedAgain = false,
): string {
  switch (status) {
    case 'answered': {
      const chosen = options?.find((o) => o.optionId === selected)
      if (chosen?.kind === 'allow_conversation') return tr('Allowed for this conversation')
      const name = nativeName(chosen?.name)
      if (name) return name
      switch (chosen?.kind) {
        case 'allow_once':
          return tr('Allowed once')
        case 'allow_always':
          return tr('Always allowed')
        case 'reject_once':
          return tr('Denied')
        case 'reject_always':
          return tr('Never allowed')
        default:
          return tr('Answered')
      }
    }
    case 'cancelled':
      return tr('Cancelled')
    default:
      // The last host's card, whose request the agent sent again to the next one: its new card is below.
      return askedAgain ? tr('Asked again below') : tr('Expired')
  }
}

/**
 * How a request reads in a line: an MCP tool's call ("memory-read_memory: read_memory") as its tool's name in words
 * and the server it comes from; anything else (a command, a file) as the agent wrote it, literal.
 */
export function requestName(title: string): { name: string; source: string | null; literal: boolean } {
  const tool = /^(.+)-(\w+): \2$/.exec(title.trim())
  if (!tool) return { name: title.trim().replace(/^`([^`]*)`$/, '$1'), source: null, literal: true }
  const words = tool[2].replace(/_/g, ' ')
  return { name: words.charAt(0).toUpperCase() + words.slice(1), source: tool[1], literal: false }
}

/** Whether an entry is an approval that no longer waits: neighbours of these fold into one line. */
export const isSettledRequest = (e: Entry) => e.kind === 'permission' && !!e.data.status && e.data.status !== 'pending'

/** How a settled request stands out; `null` for the usual one, allowed once and done. */
export type RequestState = 'failed' | 'denied' | 'never' | 'always' | 'conversation' | 'answered' | 'cancelled' | 'expired' | 'again'

export function requestState(d: EntryData): RequestState | null {
  if (d.status === 'cancelled') return 'cancelled'
  // The last host's card, whose request the agent sent again to the next one: its new card is below.
  if (d.status !== 'answered') return d.askedAgain ? 'again' : 'expired'
  if (d.failed) return 'failed'
  switch (d.options?.find((o) => o.optionId === d.selected)?.kind) {
    case 'allow_once': return null
    case 'allow_conversation': return 'conversation'
    case 'allow_always': return 'always'
    case 'reject_once': return 'denied'
    case 'reject_always': return 'never'
    default: return 'answered'
  }
}

/** A state's words on a request's own line. */
export const STATE_WORDS: Record<RequestState, string> = {
  failed: 'Failed', denied: 'Denied', never: 'Never allowed', always: 'Always allowed', conversation: 'Allowed for this conversation',
  answered: 'Answered', cancelled: 'Cancelled', expired: 'Expired', again: 'Asked again below',
}

/** What a request that went ahead with the user's yes did; the others never ran. */
const ran = (state: RequestState | null) => state === null || state === 'failed' || state === 'always' || state === 'conversation' || state === 'answered'

/** What neighbouring requests did, on their one line: how many ran, then how many ended otherwise, the failed first. */
export function runWords(entries: Entry[], tr: (s: string) => string): { title: string; ends: { text: string; state: RequestState }[] } {
  const states = entries.map((e) => requestState(e.data))
  const done = entries.filter((_, i) => ran(states[i]))
  const commands = done.every((e) => !!e.data.command && !e.data.tool)
  const title = done.length === 0 ? fill(tr('{count} tool requests'), { count: String(entries.length) })
    : done.length === 1 ? tr(commands ? 'Ran 1 command' : 'Used 1 tool')
      : fill(tr(commands ? 'Ran {count} commands' : 'Used {count} tools'), { count: String(done.length) })
  const count = (words: string, state: RequestState, ...same: RequestState[]) => {
    const n = states.filter((s) => s === state || same.includes(s!)).length
    return n ? [{ text: fill(tr(words), { count: String(n) }), state }] : []
  }
  return {
    title,
    ends: [
      ...count('{count} failed', 'failed'), ...count('{count} denied', 'denied', 'never'), ...count('{count} always allowed', 'always'),
      ...count('{count} cancelled', 'cancelled'), ...count('{count} expired', 'expired', 'again'),
    ],
  }
}

/** The host's sentence of what a request did, in the app's language. `tr` can't tell one with this few words of its own
 * from free text, so its phrase is named here. */
function requestSentence(text: string, tr: (s: string) => string): string {
  if (text.startsWith('Edit ')) return fill(tr('Edit {file}'), { file: text.slice('Edit '.length) })
  if (text.startsWith('Read ')) return fill(tr('Read {page}'), { page: text.slice('Read '.length) })
  return tr(text)
}

/** How a request reads on its line: the host's sentence for an MCP tool, what the host says it did, else its title as
 * `requestName` reads it. `code` is monospaced. */
export function requestLine(d: EntryData, tr: (s: string) => string): { text: string; source: string | null; code: boolean } {
  const title = networkTitle(d, tr) ?? (d.tool ? tr(d.tool.title) : null)
  if (title) return { text: title, source: null, code: false }
  if (d.summary) return { text: d.summary.kind === 'phrase' ? requestSentence(d.summary.text, tr) : d.summary.text, source: null, code: d.summary.kind === 'code' }
  const { name, source, literal } = requestName(d.title ?? '')
  return { text: name, source, code: literal }
}

/** A settled request's ending in the small words under it: plain for a yes or a no given once, else the chosen option's
 * own words, which alone say how far it reaches. */
export function requestEnding(d: EntryData, tr: (s: string) => string): string {
  const kind = d.status === 'answered' ? d.options?.find((o) => o.optionId === d.selected)?.kind : undefined
  if (kind === 'allow_once') return tr('Allowed')
  if (kind === 'reject_once') return tr('Denied')
  return permissionOutcomeLabel(d.status, d.selected ?? undefined, d.options, tr, d.askedAgain === true)
}

/** The longest title the notch island shows on its one line. */
const ISLAND_LINE = 56

/** Whether a request says more than its title on one short line does: a longer command, a file's change, arguments. */
export function saysMore(d: EntryData): boolean {
  const title = d.tool?.title ?? d.title ?? ''
  const lines = [title, d.command ?? ''].some((line) => line.length > ISLAND_LINE || line.includes('\n'))
  const other = !!d.command && d.command.trim() !== requestName(title).name
  return lines || other || !!d.diffs?.length || paramRows(d.arguments ?? d.input) !== null || requestDetail(d.detail) !== null
}

/**
 * The symbol of a request, so one tells from the next down a chat: by the tool's kind, and for a tool of no kind (an MCP
 * server's) by the verb its name starts with.
 */
export function requestIcon(toolKind?: string, title?: string): string {
  const byKind: Record<string, string> = { execute: 'terminal', edit: 'pencil', delete: 'trash', move: 'pencil', fetch: 'globe', read: 'doc.text', search: 'magnifyingglass' }
  if (toolKind && byKind[toolKind]) return byKind[toolKind]
  const verb = /^(.+)-(\w+): \2$/.exec(title?.trim() ?? '')?.[2].split('_')[0]
  const byVerb: Record<string, string> = { read: 'doc.text', get: 'doc.text', search: 'magnifyingglass', find: 'magnifyingglass', list: 'list.bullet', write: 'pencil', edit: 'pencil', update: 'pencil', create: 'pencil', add: 'pencil', save: 'pencil', delete: 'trash', remove: 'trash', fetch: 'globe', open: 'globe', run: 'terminal' }
  return (verb && byVerb[verb]) || 'terminal'
}

/** A request's detail as worth showing: without the Markdown fence agents wrap it in, and nothing when it is empty. */
export function requestDetail(text?: string): string | null {
  const bare = (text ?? '').trim().replace(/^```[\w-]*\n([\s\S]*?)\n?```$/, '$1').trim()
  return bare === '' || bare === '{}' || bare === '[]' ? null : bare
}

/** A request's arguments as name and value rows, when its detail is a JSON object; null otherwise. */
export function requestParams(detail: string | null): [string, string][] | null {
  if (!detail?.startsWith('{')) return null
  try {
    return paramRows(JSON.parse(detail))
  } catch {
    return null
  }
}

/**
 * What a request says beside its command and changes: its arguments as rows, then those its own text adds (each once),
 * and that text as it is when it is no JSON object, on one of Codync's own cards (`actionKind`) in the app's language,
 * unless it is the agent's note, which the card or the line shows.
 */
export function requestSays(d: EntryData, tr: (s: string) => string): { params: [string, string][] | null; text: string | null } {
  const detail = requestDetail(d.detail)
  const own = requestParams(detail)
  const rows = paramRows(d.arguments ?? d.input) ?? []
  const added = (own ?? []).filter(([name, value]) => !rows.some(([n, v]) => n === name && v === value))
  const params = [...rows, ...added]
  const said = own || (d.summary?.kind === 'note' && d.summary.text === detail) ? null : detail
  return { params: params.length ? params : null, text: said && d.actionKind ? tr(said) : said }
}

/** A choice card's question: the computer's own part (`ours`) in the app's language, a bot's words as it wrote them. */
export function decisionQuestion(d: EntryData, tr: (s: string) => string): string {
  const question = d.question ?? ''
  if (!d.ours) return question
  const [asks] = question.split('\n\n', 1)
  return tr(asks) + question.slice(asks.length)
}

/** A message in the user's place as its bubble shows it: the computer's own sentence (`ours`) in the app's language, what someone wrote as it is. */
export const sentText = (d: EntryData, tr: (s: string) => string) => (d.ours ? tr(d.text ?? '') : d.text ?? '')

/** A choice as its card shows it. */
export const decisionChoice = (d: EntryData, choice: string, tr: (s: string) => string) => (d.ours ? tr(choice) : choice)

/** An object's fields as name and value rows, or `null` for anything else or an empty one. */
export function paramRows(value: unknown): [string, string][] | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null
  const rows = Object.entries(value).map(([k, v]): [string, string] => [k, typeof v === 'string' ? v : JSON.stringify(v)])
  return rows.length ? rows : null
}
