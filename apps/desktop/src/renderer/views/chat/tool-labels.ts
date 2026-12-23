import type { Entry, EntryData, ToolIconKind } from '@shared/models'
import { paramRows } from './requests.ts'

/** Each kind of tool call's symbol: the one the app already uses for the feature the tool acts on. */
const SYMBOLS: Record<ToolIconKind, string> = {
  task: 'checklist',
  thread: 'arrow.triangle.branch',
  bot: 'bot',
  network: 'codync.network',
  memory: 'brain',
  routine: 'clock',
  workflow: 'flowchart',
  connector: 'point.3.connected.trianglepath.dotted',
  login: 'key',
  extensions: 'square.grid.2x2',
  computer: 'cursorarrow.motionlines',
  plan: 'list.bullet.clipboard',
  skill: 'book.pages',
  artifact: 'chart.bar.doc.horizontal',
  file: 'doc',
  devServer: 'server.rack',
  fallbacks: 'arrow.turn.down.right',
  decision: 'hand.point.up.left',
  question: 'questionmark.circle',
  rename: 'pencil',
  react: 'face.smiling',
  message: 'text.bubble',
  mcp: 'point.3.connected.trianglepath.dotted',
}

/** The symbol a labeled call draws; an unknown kind from a newer host reads as an MCP tool. */
export const toolSymbol = (kind: ToolIconKind): string => SYMBOLS[kind] ?? SYMBOLS.mcp

/** A labeled call's sentence in the app's language; `null` for one the host didn't label. */
export const toolTitle = (data: EntryData, tr: (s: string) => string): string | null => (data.tool ? tr(data.tool.title) : null)

/** A call's arguments as name and value rows (secrets already hidden by the host), or `null` when it kept none. */
export const toolParams = (data: EntryData): [string, string][] | null => paramRows(data.arguments ?? data.input)

/** The labeled call whose mark a folded run of approvals draws: the first, when every one shares its symbol (kind and
 * service); else `null`, for the run's generic icon. */
export function runMark(entries: Entry[]): EntryData | null {
  const first = entries[0]?.data.tool
  return first && entries.every((e) => e.data.tool?.icon === first.icon && e.data.tool?.site === first.site) ? entries[0].data : null
}

/** The other computer a remote tool's call ran on (`remote_read`, `remote_bash`, … take `computer`), shown beside the
 * tool's name; null for any other call. */
export function toolComputer(data: EntryData): string | null {
  const computer = data.tool?.server === 'remote' ? data.input?.computer : undefined
  return typeof computer === 'string' && computer.trim() ? computer.trim() : null
}
