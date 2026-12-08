import type { HostClient } from '../client/host-client'
import { Observable } from '../lib/observable'
import { trNow } from '../lib/tr-now.ts'

/** One memory entry (the host's `codync_mem::store::Entry`). */
export interface MemoryEntry {
  id: number
  /** The bot whose own layer holds it; null for what all bots share. */
  bot: string | null
  state: 'active' | 'archived' | string
  text: string
  /** user · bot · dream · imported */
  author: string
  authorBot: string | null
  pinned: boolean
  evidence: string[]
  /** The message it was learned from, while the chat still has it. */
  source?: { text: string; at: number; botId: string; entryId: string } | null
  createdAt: number
  updatedAt: number
}

export interface MemoryLayer { entries: MemoryEntry[]; used: number; cap: number }

/** One dreaming run: what it added and archived (`undone` when an older app undid it). */
export interface DreamRun {
  id: number
  at: number
  undone: boolean
  added: { id: number; text: string }[]
  archived: { id: number; text: string }[]
  /** Long-form files it added a line to. */
  files?: { name: string; shared: boolean; version: number }[]
}

/** A long-form memory file as the host last recorded it (`codync_mem::files::File`). */
export interface MemoryFile {
  bot: string | null
  name: string
  /** What it holds; an edit is made over it. */
  hash: string
  description: string | null
  tokens: number
  deleted: boolean
  updatedAt: number
}

export interface MemoryFiles {
  yours: { files: MemoryFile[]; folder: string }
  bot: { files: MemoryFile[]; folder: string }
  /** Tokens one file may hold. */
  cap: number
}

export interface MemoryFileVersion {
  id: number
  /** null: the file was deleted. */
  content: string | null
  /** user · bot · dream · computer · imported · app */
  author: string
  authorBot: string | null
  /** edit · delete · restore · undo · dream */
  cause: string
  at: number
}

/** A file as it is on disk now, a note also split for its editor, with its recent versions. */
export interface MemoryFileDetail {
  file: string
  shared: boolean
  content: string | null
  /** null: no such file yet. */
  hash: string | null
  description: string | null
  body: string | null
  path: string
  versions: MemoryFileVersion[]
}

/** What an edit answers: saved (with what to warn about), or the file as it is now when it changed meanwhile. */
export type MemoryEditResult =
  | { saved: true; file: string; hash: string | null; warnings: string[]; conflict?: undefined }
  | { conflict: { file: string; content: string | null; hash: string | null } }

/** The edit methods (`chat/memory/edit_api.rs`). */
export type MemoryEdit = 'editMemoryLine' | 'saveMemoryFile' | 'renameMemoryFile' | 'deleteMemoryFile' | 'restoreMemoryFile'

/** One of Claude Code's notes `memoryImportSources` offers. */
export interface ImportNote {
  file: string
  type: string
  description: string
  tokens: number
  /** The note it becomes. */
  as: string
  shared: boolean
  /** Brought in before. */
  imported: boolean
}

export interface ImportSource { folder: string; topic: string | null; memory: string; notes: ImportNote[] }

export interface ImportResult {
  imported: { file: string; as: string; shared: boolean }[]
  skipped: { file: string; reason: string }[]
}

/** Dreaming's last failure, until a run goes through: when, why, and how many runs in a row failed. */
export interface DreamFailure {
  at: number
  error: string
  failures: number
}

export interface MemoryView {
  /** Whether this bot uses what all bots share. */
  shared: boolean
  yours: MemoryLayer
  bot: MemoryLayer
  dreams: DreamRun[]
  /** Set while dreaming keeps failing; an older host never sends it. */
  dreamFailure?: DreamFailure | null
  /** Claude Code's own notes for the bot's project folder, read-only. */
  projectMemory: { path: string; text: string } | null
  memoryRev: number
  /** The long-form files of both layers. */
  files?: MemoryFiles
}

const OLDER_HOST = "Update Codync on your computer to see this bot's memory."

/** One bot's memory: the bot changes it, and so does the user through the edit methods. */
export class MemoryStore extends Observable {
  view: MemoryView | null = null
  error: string | null = null
  private request = 0

  constructor(readonly botId: string, private readonly client: () => Promise<HostClient>) { super() }

  async load() {
    const request = ++this.request
    try {
      const view = await (await this.client()).call<MemoryView>('memory', { botId: this.botId })
      // A host before 2.18.0 answers with its old memory listing, which has no layers or dreams.
      if (!Array.isArray(view.dreams)) throw new Error(OLDER_HOST)
      if (request === this.request) {
        this.view = view
        this.error = null
      }
    } catch (error) {
      if (request === this.request) this.error = message(error)
    }
    this.changed()
  }

  /** A long-form file as it is now. */
  async file(name: string, shared: boolean): Promise<MemoryFileDetail | null> {
    try {
      return await (await this.client()).call<MemoryFileDetail>('memoryFile', { botId: this.botId, file: name, shared })
    } catch (error) {
      this.error = message(error)
      this.changed()
      return null
    }
  }

  /** One of the user's edits in a layer (`shared`: "yours"); a refusal throws with the host's reason. */
  async edit(method: MemoryEdit, shared: boolean, body: object): Promise<MemoryEditResult> {
    try {
      return await (await this.client()).call<MemoryEditResult>(method, { botId: this.botId, shared, ...body })
    } finally {
      // `memoryRev` moves too, but the screen shouldn't wait for the event.
      void this.load()
    }
  }

  /** The notes Claude Code keeps for this bot's folders. */
  async importSources() {
    return (await (await this.client()).call<{ sources: ImportSource[] }>('memoryImportSources', { botId: this.botId })).sources
  }

  async importNotes(files: { folder: string; file: string }[]) {
    try {
      return await (await this.client()).call<ImportResult>('importMemory', { botId: this.botId, files })
    } finally {
      void this.load()
    }
  }
}

/** Who wrote an entry, for its detail line. */
export function authorLabel(entry: MemoryEntry, botName: (id: string | null) => string) {
  switch (entry.author) {
    case 'user': return trNow('You wrote it')
    case 'bot': return trNow('{name} remembered it').replaceAll('{name}', () => botName(entry.authorBot))
    case 'dream': return trNow('Dreaming')
    default: return trNow('Moved from the old memory')
  }
}

/** Who made a note's version and how, for the history. */
export function versionLabel(version: MemoryFileVersion, botName: (id: string | null) => string) {
  const by = version.author === 'user' || version.author === 'app' ? trNow('You')
    : version.author === 'bot' ? botName(version.authorBot)
    : version.author === 'dream' ? trNow('Dreaming')
    : version.author === 'imported' ? trNow('Imported')
    : trNow('This computer')
  switch (version.cause) {
    case 'delete': return trNow('{name} deleted it').replaceAll('{name}', () => by)
    case 'restore': return trNow('{name} brought back a version').replaceAll('{name}', () => by)
    case 'undo': return trNow('{name} undid a change').replaceAll('{name}', () => by)
    default: return trNow('{name} changed it').replaceAll('{name}', () => by)
  }
}

function message(error: unknown) { return error instanceof Error ? error.message : String(error) }
