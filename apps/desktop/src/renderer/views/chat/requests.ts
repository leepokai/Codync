import type { Entry, PermissionOption } from '@shared/models'

const nativeName = (name?: string | null) => (typeof name === 'string' ? name.trim() : '')

/** Codync's words for a scope the host recognized; empty when the option does not declare one. */
function permissionScopeLabel(scope: string | undefined, outcome: boolean, tr: (s: string) => string): string {
  switch (scope) {
    case 'session':
      return tr(outcome ? 'Allowed for this session' : 'Allow for this session')
    case 'project':
      return tr(outcome ? 'Always allowed in this project' : 'Always allow in this project')
    case 'global':
      return tr(outcome ? 'Always allowed in all projects' : 'Always allow in all projects')
    default:
      return ''
  }
}

/**
 * Label for a permission option: the agent's own words for it, since only they say its real reach ("Always allow
 * `create_issue`"); Codync's words for a scope the host recognized when they are blank, then its standard label.
 */
export function permissionOptionLabel(o: PermissionOption, tr: (s: string) => string): string {
  const name = nativeName(o.name)
  if (name) return name
  const scoped = permissionScopeLabel(o.scope, false, tr)
  if (scoped) return scoped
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

/** Label for a settled permission card: the chosen option's own name, its recognized scope when blank, or Codync's kind words. */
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
      const name = nativeName(chosen?.name)
      if (name) return name
      const scoped = permissionScopeLabel(chosen?.scope, true, tr)
      if (scoped) return scoped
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

/**
 * What an answered (or cancelled, or expired) approval ended in; null while it waits or for any other entry. The chosen
 * option's identity is part of it, including its inferred reach: the same `allow_always` id can mean project scope in
 * one card and nothing in another, so a folded run's one line is true of every row in it.
 */
export function settledAs(e: Entry): string | null {
  if (e.kind !== 'permission' || !e.data.status || e.data.status === 'pending') return null
  const chosen = e.data.options?.find((o) => o.optionId === e.data.selected)
  const name = nativeName(chosen?.name)
  // A card asked again after a restart reads unlike a plainly expired one, so the two don't fold together.
  const again = e.data.askedAgain === true ? ':again' : ''
  if (!chosen) return `${e.data.status}${again}:`
  const scope = ['session', 'project', 'global'].includes(chosen.scope ?? '') ? chosen.scope : ''
  return `${e.data.status}${again}:${chosen.kind}:${chosen.optionId}:${name}:${scope}`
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

/** An object's fields as name and value rows, or `null` for anything else or an empty one. */
export function paramRows(value: unknown): [string, string][] | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null
  const rows = Object.entries(value).map(([k, v]): [string, string] => [k, typeof v === 'string' ? v : JSON.stringify(v)])
  return rows.length ? rows : null
}
