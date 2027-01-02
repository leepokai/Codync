/** Drafts saved before 2.20.1 were keyed `["<bot>",null]`; a thread's (`["<bot>","<root>"]`) is dropped. */
function chatOf(key: string): string | null {
  let old: unknown
  try { old = JSON.parse(key) } catch { return key }
  if (!Array.isArray(old)) return key
  return old.length === 2 && typeof old[0] === 'string' && old[1] === null ? old[0] : null
}

/** One computer's draft texts, kept outside the legacy whole-record storage. */
export interface ComposerDraftShelf {
  load(): Promise<Array<[string, unknown]>>
  put(draft: string, text: string): Promise<void>
  delete(draft: string): Promise<void>
}

const queues = new Map<string, Promise<void>>()

function queued<T>(key: string, work: () => Promise<T>): Promise<T> {
  const run = (queues.get(key) ?? Promise.resolve()).then(work)
  const idle = run.then(() => {}, () => {})
  queues.set(key, idle)
  void idle.then(() => { if (queues.get(key) === idle) queues.delete(key) })
  return run
}

/** Text belongs to a chat, independent of a mounted editor or transcript cache. */
export class ComposerDrafts {
  private values = new Map<string, string>()
  private pasted = new Map<string, string[]>()
  private listeners = new Set<() => void>()
  private retired = false
  /** Drafts edited or emptied before the saved ones arrived: those stay as the edit left them. */
  private touched = new Set<string>()
  private legacyRows: Array<[string, string]> = []
  private legacyPending = false

  private storage: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>
  private key: string
  private onSaveError?: () => void
  private onRestoreError?: () => void
  private shelf: ComposerDraftShelf | null
  readonly ready: Promise<void>

  constructor(
    storage: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>,
    key: string,
    onSaveError?: () => void,
    shelf: ComposerDraftShelf | null = null,
    onRestoreError?: () => void,
  ) {
    this.storage = storage
    this.key = key
    this.onSaveError = onSaveError
    this.onRestoreError = onRestoreError
    this.shelf = shelf
    try {
      const raw = storage.getItem(key)
      this.legacyPending = raw !== null
      const saved: unknown = JSON.parse(raw ?? 'null')
      if (Array.isArray(saved)) {
        for (const row of saved) {
          if (Array.isArray(row) && row.length === 2 && typeof row[0] === 'string' && typeof row[1] === 'string') {
            const chat = chatOf(row[0])
            if (chat) {
              this.values.set(chat, row[1])
              this.legacyRows.push([chat, row[1]])
            }
          }
        }
      }
    // eslint-disable-next-line no-restricted-syntax -- a damaged or unavailable store must not prevent typing
    } catch {}
    this.ready = shelf ? queued(key, () => this.restore(shelf)) : Promise.resolve()
  }

  private async restore(shelf: ComposerDraftShelf) {
    let rows: Array<[string, unknown]>
    try {
      rows = await shelf.load()
    } catch {
      this.onRestoreError?.()
      return
    }
    if (this.retired) return
    const savedDrafts = new Set<string>()
    for (const [draft, saved] of rows) {
      savedDrafts.add(draft)
      if (this.touched.has(draft)) continue
      if (typeof saved === 'string' && saved) this.values.set(draft, saved)
      else this.values.delete(draft)
    }
    this.notify()
    if (!this.legacyPending) return
    try {
      for (const [draft, legacy] of this.legacyRows) {
        if (this.retired) return
        if (this.touched.has(draft) || savedDrafts.has(draft)) continue
        await shelf.put(draft, legacy)
      }
    } catch {
      this.onSaveError?.()
      return
    }
    if (this.retired) return
    try {
      this.storage.removeItem(this.key)
      this.legacyPending = false
    } catch { this.onSaveError?.() }
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => { this.listeners.delete(listener) }
  }

  get(bot: string) {
    return this.values.get(bot) ?? ''
  }

  set(bot: string, text: string) {
    if (this.retired) return
    this.touched.add(bot)
    if (text) this.values.set(bot, text)
    else this.values.delete(bot)
    this.save(bot)
  }

  /** `texts` went into the draft without being typed: pasted, or in a message brought back to it. Kept while the app runs. */
  addPasted(bot: string, texts: string[]) {
    this.pasted.set(bot, [...(this.pasted.get(bot) ?? []), ...texts])
  }

  /** What was pasted into the draft since its last message, taken for the one it goes out as. */
  takePasted(bot: string): string[] {
    const pasted = this.pasted.get(bot) ?? []
    this.pasted.delete(bot)
    return pasted
  }

  /** The chat's draft and its artifacts' (`artifactDraftKey`). */
  removeBot(bot: string) {
    if (this.retired) return
    this.drop((draft) => draft === bot || draft.startsWith(`${bot}/`))
  }

  clear() {
    if (this.retired) return
    this.drop(() => true)
  }

  /** Now, and again once the saved ones are in, so none of them comes back. */
  private drop(match: (draft: string) => boolean) {
    const run = () => {
      for (const draft of new Set([...this.values.keys(), ...this.pasted.keys()])) {
        if (match(draft)) {
          this.pasted.delete(draft)
          this.set(draft, '')
        }
      }
    }
    run()
    void this.ready.then(run)
  }

  retire() {
    this.retired = true
  }

  private save(draft: string) {
    // Save on each edit, including clearing after submission; no unmount/debounce race.
    const shelf = this.shelf
    if (shelf) {
      const text = this.values.get(draft)
      void queued(this.key, async () => {
        if (text === undefined) {
          if (this.legacyPending) await shelf.put(draft, '')
          else await shelf.delete(draft)
        } else await shelf.put(draft, text)
      }).catch(() => { this.onSaveError?.() })
    } else {
      try { this.storage.setItem(this.key, JSON.stringify([...this.values])) } catch { this.onSaveError?.() }
    }
    this.notify()
  }

  private notify() {
    for (const listener of this.listeners) listener()
  }
}
