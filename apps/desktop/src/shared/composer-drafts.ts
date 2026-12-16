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

export function isRecall(value: unknown): value is RecalledThreadEntry {
  if (!value || typeof value !== 'object') return false
  const { computerId, hostId, botId, taskId, threadId, entryId, seq } = value as Partial<RecalledThreadEntry>
  return [computerId, hostId, botId, taskId, threadId, entryId].every((id) => typeof id === 'string' && !!id) &&
    typeof seq === 'number' && Number.isSafeInteger(seq) && seq > 0 && seq < Number.MAX_SAFE_INTEGER
}

/** Text belongs to a chat, independent of a mounted editor or transcript cache. */
export class ComposerDrafts {
  private values = new Map<string, { text: string; recalls?: readonly RecalledThreadEntry[] | null; edit?: string }>()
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
            const edit = typeof row[3] === 'string' ? row[3] : undefined
            const recalls = row.length === 2 || (edit && row[1] === '' && row[2] === null) ? undefined :
              Array.isArray(row[2]) && row[2].every(isRecall) ? row[2] : null
            if (chat) this.values.set(chat, { text: row[1], recalls, edit })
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

  claimEdit(key: string, nonce: string) {
    const draft = this.values.get(key)
    if (this.retired || !draft?.recalls?.length) return false
    this.values.set(key, { ...draft, edit: nonce })
    return this.save()
  }

  hasEditClaim(key: string) {
    return this.values.get(key)?.edit !== undefined
  }

  claimsEdit(key: string, nonce: string) {
    return this.values.get(key)?.edit === nonce
  }

  // Keep the claim until IndexedDB confirms the old composer files are gone.
  clearClaimedEdit(key: string, nonce: string) {
    if (this.retired || !this.claimsEdit(key, nonce)) return
    this.values.set(key, { text: '', edit: nonce })
    this.save()
  }

  releaseEditClaim(key: string, nonce: string) {
    const draft = this.values.get(key)
    if (this.retired || draft?.edit !== nonce) return
    if (!draft.text && draft.recalls === undefined) this.values.delete(key)
    else this.values.set(key, { text: draft.text, recalls: draft.recalls })
    this.save()
  }

  releaseUnmatchedEditClaims(active: ReadonlySet<string>) {
    for (const [key, { edit }] of this.values) if (edit && !active.has(edit)) this.releaseEditClaim(key, edit)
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
    const rows = [...this.values].map(([key, { text, recalls, edit }]) =>
      edit ? [key, text, recalls, edit] : recalls === undefined ? [key, text] : [key, text, recalls])
    let saved = false
    try {
      this.storage.setItem(this.key, JSON.stringify(rows))
      saved = true
    } catch { this.onSaveError?.() }
    for (const listener of this.listeners) listener()
    return saved
  }
}
