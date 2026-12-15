/** Drafts saved before 2.20.1 were keyed `["<bot>",null]`; a thread's (`["<bot>","<root>"]`) is dropped. */
function chatOf(key: string): string | null {
  let old: unknown
  try { old = JSON.parse(key) } catch { return key }
  if (!Array.isArray(old)) return key
  return old.length === 2 && typeof old[0] === 'string' && old[1] === null ? old[0] : null
}

export interface RecalledThreadEntry {
  computerId: string
  hostId: string
  botId: string
  taskId: string
  threadId: string
  entryId: string
  seq: number
}

const noRecalls: readonly RecalledThreadEntry[] = []

function isRecall(value: unknown): value is RecalledThreadEntry {
  if (!value || typeof value !== 'object') return false
  const { computerId, hostId, botId, taskId, threadId, entryId, seq } = value as Partial<RecalledThreadEntry>
  return [computerId, hostId, botId, taskId, threadId, entryId].every((id) => typeof id === 'string' && !!id) &&
    typeof seq === 'number' && Number.isSafeInteger(seq) && seq > 0 && seq < Number.MAX_SAFE_INTEGER
}

/** Text belongs to a chat, independent of a mounted editor or transcript cache. */
export class ComposerDrafts {
  private values = new Map<string, { text: string; recalls?: readonly RecalledThreadEntry[] | null }>()
  private listeners = new Set<() => void>()
  private retired = false

  private storage: Pick<Storage, 'getItem' | 'setItem'>
  private key: string
  private onSaveError?: () => void

  constructor(storage: Pick<Storage, 'getItem' | 'setItem'>, key: string, onSaveError?: () => void) {
    this.storage = storage
    this.key = key
    this.onSaveError = onSaveError
    try {
      const saved: unknown = JSON.parse(storage.getItem(key) ?? 'null')
      if (Array.isArray(saved)) {
        for (const row of saved) {
          if (Array.isArray(row) && row.length >= 2 && typeof row[0] === 'string' && typeof row[1] === 'string') {
            const chat = chatOf(row[0])
            const recalls = row.length === 2 ? undefined : Array.isArray(row[2]) && row[2].every(isRecall) ? row[2] : null
            if (chat) this.values.set(chat, { text: row[1], recalls })
          }
        }
      }
    // eslint-disable-next-line no-restricted-syntax -- a damaged or unavailable store must not prevent typing
    } catch {}
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => { this.listeners.delete(listener) }
  }

  get(bot: string) {
    return this.values.get(bot)?.text ?? ''
  }

  threadRecalls(key: string): readonly RecalledThreadEntry[] | null {
    const recalls = this.values.get(key)?.recalls
    return recalls === undefined ? noRecalls : recalls
  }

  set(bot: string, text: string, recalled?: RecalledThreadEntry) {
    if (this.retired) return
    const before = this.values.get(bot)?.recalls
    const recalls = recalled && before !== null ? [...(before ?? noRecalls), recalled] : before
    if (text || recalls !== undefined) this.values.set(bot, { text, recalls })
    else this.values.delete(bot)
    this.save()
  }

  remove(key: string) {
    if (!this.retired && this.values.delete(key)) this.save()
  }

  /** The chat's draft and its artifacts' (`artifactDraftKey`). */
  removeBot(bot: string) {
    if (this.retired) return
    for (const key of [...this.values.keys()]) if (key === bot || key.startsWith(`${bot}/`)) this.values.delete(key)
    this.save()
  }

  clear() {
    if (this.retired) return
    this.values.clear()
    this.save()
  }

  retire() {
    this.retired = true
  }

  private save() {
    // Save on each edit, including clearing after submission; no unmount/debounce race.
    const rows = [...this.values].map(([key, { text, recalls }]) => recalls === undefined ? [key, text] : [key, text, recalls])
    try { this.storage.setItem(this.key, JSON.stringify(rows)) } catch { this.onSaveError?.() }
    for (const listener of this.listeners) listener()
  }
}
