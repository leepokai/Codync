import { isRecall, type RecalledThreadEntry } from '../../shared/composer-drafts.ts'
import type { OutgoingFile } from './outgoing-files'

/** One computer's persisted draft files and recalled edits. */
export interface DraftFileShelf {
  load(): Promise<Array<[string, unknown]>>
  put(draft: string, value: OutgoingFile[] | SavedThreadEdit): Promise<void>
  delete(draft: string): Promise<void>
  clear(): Promise<void>
}

export interface SavedThreadEdit {
  /** An accepted recall with no send attempt; only Draft kept can recover it. */
  kind?: 'moved-recall'
  nonce: string
  text: string
  files: OutgoingFile[]
  recalls: readonly RecalledThreadEntry[]
  createdAt: number
  prior?: readonly { nonce: string; entryId: string; seq: number }[]
}

const editPrefix = '/recalled-thread-send/'

function isThreadEdit(value: unknown): value is SavedThreadEdit {
  if (!value || typeof value !== 'object') return false
  const { kind, nonce, text, files, recalls, createdAt, prior } = value as Partial<SavedThreadEdit>
  return (kind === undefined || kind === 'moved-recall') &&
    typeof nonce === 'string' && !!nonce && typeof text === 'string' && typeof createdAt === 'number' &&
    Array.isArray(files) && files.every(isFile) && (kind === 'moved-recall' || !!text.trim() || files.length > 0) &&
    Array.isArray(recalls) && recalls.length > 0 && recalls.every(isRecall) &&
    (prior === undefined || (Array.isArray(prior) && prior.every((row) => row &&
      typeof row.nonce === 'string' && !!row.nonce && typeof row.entryId === 'string' && !!row.entryId &&
      Number.isSafeInteger(row.seq) && row.seq > 0)))
}

const none: OutgoingFile[] = []

function isFile(f: unknown): f is OutgoingFile {
  if (!f || typeof f !== 'object') return false
  const { id, name, data } = f as Record<string, unknown>
  return typeof id === 'string' && typeof name === 'string' && data instanceof Uint8Array
}

const isBotDraft = (key: string, bot: string) => key === bot || key.startsWith(`${bot}/`)
const isBotEdit = (edit: SavedThreadEdit, bot: string) => edit.recalls.some(({ botId }) => botId === bot)

/**
 * The files of each message box's draft (by its draft key, as `ComposerDrafts` keeps its text), kept on `shelf` so
 * switching chats or reopening the app brings them back. Saved ones arrive a moment after start (`ready`); a saved
 * file that can't be read is left out and counted (`onLost`, 0 when the shelf itself couldn't be read).
 */
export class DraftFiles {
  private values = new Map<string, OutgoingFile[]>()
  private listeners = new Set<() => void>()
  private retired = false
  private state: 'loading' | 'loaded' | 'failed' | 'retrying' | 'unavailable'
  get loadState() { return this.state }
  get hasLoaded() { return this.state === 'loaded' }
  /** Drafts emptied (sent, or their chips removed) before the saved files arrived: those stay out. */
  private emptied = new Set<string>()
  // A retry can read back local additions that have since been removed from the composer.
  private touchedFiles = new Map<string, Set<string>>()
  private removedBots = new Set<string>()
  private reading: Promise<void>
  get ready() { return this.reading }
  readonly savedThreadEdits = new Map<string, SavedThreadEdit>()
  private shelf: DraftFileShelf | null
  private onSaveError: () => void
  private onLost: (files: number) => void

  constructor(shelf: DraftFileShelf | null, onLost: (files: number) => void, onSaveError: () => void) {
    this.shelf = shelf
    this.onSaveError = onSaveError
    this.onLost = onLost
    this.state = shelf ? 'loading' : 'unavailable'
    this.reading = shelf ? this.read(shelf) : Promise.resolve()
  }

  retryLoad(current: () => boolean) {
    if (!this.shelf || this.retired || this.state !== 'failed' || !current()) return
    this.state = 'retrying'
    this.reading = this.read(this.shelf, current)
    this.notify()
    return this.reading
  }

  private async read(shelf: DraftFileShelf, current = () => true) {
    let rows: Array<[string, unknown]>
    try {
      rows = await shelf.load()
    } catch {
      if (this.retired) return
      this.state = 'failed'
      if (current()) this.onLost(0)
      this.notify()
      return
    }
    if (this.retired) return
    if (current()) this.restore(rows)
    else {
      this.state = 'failed'
      this.notify()
    }
  }

  private restore(rows: Array<[string, unknown]>) {
    const retrying = this.state === 'retrying'
    const writes = new Set(retrying ? this.touchedFiles.keys() : [])
    const removedBots = [...this.removedBots]
    this.state = 'loaded'
    let lost = 0
    for (const [draft, saved] of rows) {
      if (draft.startsWith(editPrefix)) {
        const slot = draft.slice(editPrefix.length)
        if (!isThreadEdit(saved)) lost++
        else if (removedBots.some((bot) => isBotEdit(saved, bot))) writes.add(draft)
        else if (!this.savedThreadEdits.has(slot)) this.savedThreadEdits.set(slot, saved)
        continue
      }
      if (removedBots.some((bot) => isBotDraft(draft, bot))) {
        writes.add(draft)
        continue
      }
      if (this.emptied.has(draft)) continue
      const list: unknown[] = Array.isArray(saved) ? saved : [saved]
      const files = list.filter(isFile)
      lost += list.length - files.length
      // Files added before the saved ones arrived go after them.
      const added = this.values.get(draft) ?? none
      const touched = retrying ? this.touchedFiles.get(draft) : undefined
      const restored = touched ? files.filter(({ id }) => !touched.has(id)) : files
      if (restored.length) this.values.set(draft, [...restored, ...added])
      if (restored.length !== list.length || added.length) writes.add(draft)
    }
    this.emptied.clear()
    this.touchedFiles.clear()
    this.removedBots.clear()
    for (const draft of writes) void this.persist(draft)
    if (lost) this.onLost(lost)
    this.notify()
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => { this.listeners.delete(listener) }
  }

  get(draft: string): OutgoingFile[] {
    return this.values.get(draft) ?? none
  }

  set(draft: string, files: OutgoingFile[]) {
    if (this.retired) return
    if (this.shelf && !this.hasLoaded) {
      if (!files.length) this.emptied.add(draft)
      const touched = this.touchedFiles.get(draft) ?? new Set<string>()
      for (const { id } of files) touched.add(id)
      this.touchedFiles.set(draft, touched)
    }
    if (files.length) this.values.set(draft, files)
    else this.values.delete(draft)
    const saved = this.persist(draft)
    this.notify()
    return saved
  }

  async keepThreadEdit(slot: string, edit: SavedThreadEdit) {
    await this.ready
    if (this.retired) throw new Error('Draft storage is unavailable')
    const previous = this.savedThreadEdits.get(slot)
    this.savedThreadEdits.set(slot, edit)
    try {
      if (!this.shelf) throw new Error('Draft storage is unavailable')
      await this.shelf.put(editPrefix + slot, edit)
    } catch (error) {
      // A recall already removed the original, so keep it in Draft kept even if the disk write fails.
      if (edit.kind !== 'moved-recall' && this.savedThreadEdits.get(slot) === edit) {
        if (previous) this.savedThreadEdits.set(slot, previous)
        else this.savedThreadEdits.delete(slot)
      }
      throw error
    }
  }

  async removeThreadEdit(slot: string) {
    await this.ready
    if (this.retired) return
    const edit = this.savedThreadEdits.get(slot)
    try {
      await this.shelf?.delete(editPrefix + slot)
      if (this.savedThreadEdits.get(slot) === edit) this.savedThreadEdits.delete(slot)
    } catch {
      if (!this.retired) this.onSaveError()
    }
  }

  /** The chat's draft files, including attachments saved for pending thread edits. */
  removeBot(bot: string) {
    if (this.retired) return
    // Filter unread rows before publishing a successful load; leave new in-memory drafts alone.
    if (this.shelf && !this.hasLoaded) this.removedBots.add(bot)
    for (const draft of [...this.values.keys()]) if (isBotDraft(draft, bot)) void this.set(draft, none)
    for (const [slot, edit] of this.savedThreadEdits) {
      if (!isBotEdit(edit, bot)) continue
      this.savedThreadEdits.delete(slot)
      void this.persist(editPrefix + slot)
    }
  }

  clear() {
    const run = () => { for (const draft of [...this.values.keys()]) void this.set(draft, none) }
    run()
    void this.ready.then(run)
  }

  replacement(shelf: DraftFileShelf | null): DraftFiles {
    this.retire()
    // The new host has a separate shelf, including when the old files cannot be erased.
    void this.shelf?.clear().catch((error: unknown) => console.warn('Could not remove the previous host’s draft files', error))
    return new DraftFiles(shelf, this.onLost, this.onSaveError)
  }

  retire() {
    this.retired = true
  }

  private persist(draft: string) {
    if (!this.shelf) return
    const value = draft.startsWith(editPrefix) ? this.savedThreadEdits.get(draft.slice(editPrefix.length)) : this.values.get(draft)
    return (value ? this.shelf.put(draft, value) : this.shelf.delete(draft)).then(() => true, () => {
      if (!this.retired) this.onSaveError()
      return false
    })
  }

  private notify() {
    for (const listener of this.listeners) listener()
  }
}

/** The IndexedDB database every shelf of this window is in. */
export const draftFilesDatabase = 'codync-draft-files'
const table = 'drafts'

function request<T>(r: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    r.onsuccess = () => resolve(r.result)
    r.onerror = () => reject(r.error ?? new Error('IndexedDB request failed'))
  })
}

/** A write is kept once its transaction completes; one aborted later (out of space) rejects. */
function committed(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve()
    tx.onabort = () => reject(tx.error ?? new Error('IndexedDB write aborted'))
  })
}

/** The shelf in this window's IndexedDB, one per account context and computer (`scope`); null where there is none. */
export function indexedDbShelf(scope: string): DraftFileShelf | null {
  if (typeof indexedDB === 'undefined') return null
  let db: Promise<IDBDatabase> | undefined
  let openFailed = false
  const open = async () => {
    const opening = indexedDB.open(draftFilesDatabase, 1)
    opening.onupgradeneeded = () => { opening.result.createObjectStore(table) }
    return request(opening)
  }
  const store = async (mode: IDBTransactionMode, options?: IDBTransactionOptions) =>
    (await (db ??= open().catch((error: unknown) => {
      openFailed = true
      throw error
    }))).transaction(table, mode, options).objectStore(table)
  const range = IDBKeyRange.bound([scope], [scope, []])
  return {
    load: async () => {
      // A failed open stays failed for writes until a read explicitly retries it.
      if (openFailed) {
        db = undefined
        openFailed = false
      }
      const s = await store('readonly')
      const [keys, values] = await Promise.all([request(s.getAllKeys(range)), request(s.getAll(range))])
      return keys.map((k, i) => [String((k as unknown[])[1]), values[i]])
    },
    put: async (draft, value) => {
      const s = await store('readwrite', draft.startsWith(editPrefix) ? { durability: 'strict' } : undefined)
      s.put(value, [scope, draft])
      await committed(s.transaction)
    },
    clear: async () => {
      const s = await store('readwrite')
      s.delete(range)
      await committed(s.transaction)
    },
    delete: async (draft) => {
      const s = await store('readwrite')
      s.delete([scope, draft])
      await committed(s.transaction)
    },
  }
}
