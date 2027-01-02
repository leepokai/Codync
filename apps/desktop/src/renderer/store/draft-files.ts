import type { ComposerDraftShelf } from '@shared/composer-drafts'
import type { OutgoingFile } from './outgoing-files'

/** Where one computer's draft files are kept: a record of files per draft. */
export interface DraftFileShelf {
  load(): Promise<Array<[string, unknown]>>
  put(draft: string, files: OutgoingFile[]): Promise<void>
  delete(draft: string): Promise<void>
}

const none: OutgoingFile[] = []

function isFile(f: unknown): f is OutgoingFile {
  if (!f || typeof f !== 'object') return false
  const { id, name, data } = f as Record<string, unknown>
  return typeof id === 'string' && typeof name === 'string' && data instanceof Uint8Array
}

/**
 * The files of each message box's draft (by its draft key, as `ComposerDrafts` keeps its text), kept on `shelf` so
 * switching chats or reopening the app brings them back. Saved ones arrive a moment after start (`ready`); a saved
 * file that can't be read is left out and counted (`onLost`, 0 when the shelf itself couldn't be read).
 */
export class DraftFiles {
  private values = new Map<string, OutgoingFile[]>()
  private listeners = new Set<() => void>()
  private retired = false
  private loaded = false
  /** Drafts emptied (sent, or their chips removed) before the saved files arrived: those stay out. */
  private emptied = new Set<string>()
  readonly ready: Promise<void>
  private shelf: DraftFileShelf | null
  private onSaveError: () => void

  constructor(shelf: DraftFileShelf | null, onLost: (files: number) => void, onSaveError: () => void) {
    this.shelf = shelf
    this.onSaveError = onSaveError
    this.ready = shelf ? shelf.load().then((rows) => this.restore(rows, onLost), () => onLost(0)) : Promise.resolve()
  }

  private restore(rows: Array<[string, unknown]>, onLost: (files: number) => void) {
    this.loaded = true
    if (this.retired) return
    let lost = 0
    for (const [draft, saved] of rows) {
      if (this.emptied.has(draft)) continue
      const list: unknown[] = Array.isArray(saved) ? saved : [saved]
      const files = list.filter(isFile)
      lost += list.length - files.length
      // Files added before the saved ones arrived go after them.
      const added = this.values.get(draft) ?? none
      if (files.length) this.values.set(draft, [...files, ...added])
      if (files.length !== list.length || added.length) this.persist(draft)
    }
    if (lost) onLost(lost)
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
    if (!this.loaded && !files.length) this.emptied.add(draft)
    if (files.length) this.values.set(draft, files)
    else this.values.delete(draft)
    this.persist(draft)
    this.notify()
  }

  /** The chat's draft files and its artifacts' and threads' (their keys start with the bot's id). */
  removeBot(bot: string) {
    this.drop((draft) => draft === bot || draft.startsWith(`${bot}/`))
  }

  clear() {
    this.drop(() => true)
  }

  /** Now, and again once the saved ones are in, so none of them comes back. */
  private drop(match: (draft: string) => boolean) {
    const run = () => { for (const draft of [...this.values.keys()]) if (match(draft)) this.set(draft, none) }
    run()
    void this.ready.then(run)
  }

  retire() {
    this.retired = true
  }

  private persist(draft: string) {
    if (!this.shelf) return
    const files = this.values.get(draft)
    void (files ? this.shelf.put(draft, files) : this.shelf.delete(draft)).catch(this.onSaveError)
  }

  private notify() {
    for (const listener of this.listeners) listener()
  }
}

/** The IndexedDB database every shelf of this window is in. */
export const draftFilesDatabase = 'codync-draft-files'
export const draftTextsDatabase = 'codync-draft-texts'
const fileTable = 'drafts'
const textTable = 'texts'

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

async function openDraftDatabase(database: string, table: string, onclose: () => void) {
  const opening = indexedDB.open(database, 1)
  opening.onupgradeneeded = () => { opening.result.createObjectStore(table) }
  const db = await request(opening)
  db.onversionchange = () => {
    db.close()
    onclose()
  }
  return db
}

function objectStoreShelf(database: string, scope: string, table: string) {
  let db: Promise<IDBDatabase> | null = null
  const open = () => {
    if (db) return db
    const opening = openDraftDatabase(database, table, () => { if (db === opening) db = null })
    db = opening
    void opening.catch(() => { if (db === opening) db = null })
    return opening
  }
  const store = async (mode: IDBTransactionMode) => (await open()).transaction(table, mode).objectStore(table)
  return {
    load: async () => {
      const range = IDBKeyRange.bound([scope], [scope, []])
      const s = await store('readonly')
      const [keys, values] = await Promise.all([request(s.getAllKeys(range)), request(s.getAll(range))])
      return keys.map((k, i) => [String((k as unknown[])[1]), values[i]] as [string, unknown])
    },
    put: async (draft: string, value: unknown) => {
      const s = await store('readwrite')
      s.put(value, [scope, draft])
      await committed(s.transaction)
    },
    delete: async (draft: string) => {
      const s = await store('readwrite')
      s.delete([scope, draft])
      await committed(s.transaction)
    },
  }
}

/** The file shelf in this window's IndexedDB, one per account context and computer (`scope`); null where there is none. */
export function indexedDbShelf(scope: string): DraftFileShelf | null {
  if (typeof indexedDB === 'undefined') return null
  return objectStoreShelf(draftFilesDatabase, scope, fileTable)
}

/** The draft-text shelf in this window's IndexedDB, outside localStorage's small shared quota. */
export function indexedDbTextShelf(scope: string, database = draftTextsDatabase): ComposerDraftShelf | null {
  if (typeof indexedDB === 'undefined') return null
  return objectStoreShelf(database, scope, textTable)
}
