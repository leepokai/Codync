import type { Attachment, SharedFile } from '@shared/models'
import { decodeFileChunk, FILE_CHUNK_SIZE, sha256Hex, validateSharedFile } from '../../shared/files.ts'
import type { HostClient } from '../client/host-client'
import { trNow } from '../lib/tr-now.ts'

export type DownloadState = { kind: 'downloading'; received: number } | { kind: 'saved' } | { kind: 'failed'; message: string }
/** How a save ended: `cancelled` also covers one that never started (already running, or the store retired). */
export type DownloadOutcome = 'saved' | 'failed' | 'cancelled'
interface Job { cancelled: boolean; handle: string | null }
interface Source {
  file: SharedFile
  read: (offset: number) => Uint8Array | Promise<Uint8Array>
}

/** Scoped to one computer store; retiring it cannot save a file into another account. */
export class FileDownloads {
  readonly states = new Map<string, DownloadState>()
  private jobs = new Map<string, Job>()
  private retired = false
  private changed: () => void
  constructor(changed: () => void) { this.changed = changed }

  cancel(id: string) {
    const job = this.jobs.get(id)
    if (!job) return
    job.cancelled = true
    this.jobs.delete(id)
    this.states.delete(id)
    if (job.handle) void window.codync.files.cancel(job.handle).catch(console.error)
    this.changed()
  }

  retire() { this.retired = true; for (const id of this.jobs.keys()) this.cancel(id) }

  /** The download button: cancels the file's download under way, else starts one. */
  toggle(client: HostClient | null, entryId: string, file: SharedFile) {
    if (this.jobs.has(file.id)) this.cancel(file.id)
    else void this.save(client, entryId, file)
  }

  save(client: HostClient | null, entryId: string, file: SharedFile) {
    return this.saveFrom(file.id, () => {
      validateSharedFile(file)
      if (!client) throw new Error(trNow('Connect to this computer to download the file'))
      return { file, read: async (offset) => decodeFileChunk(await client.readFile(entryId, file.id, offset), file.size, offset) }
    })
  }

  saveBytes(key: string, attachment: Attachment, data: Uint8Array, current: () => boolean) {
    return this.saveFrom(key, async () => {
      const bytes = data.buffer instanceof ArrayBuffer
        ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data)
      const file = { ...attachment, sha256: await sha256Hex(bytes) }
      validateSharedFile(file)
      return { file, read: (offset) => bytes.subarray(offset, offset + FILE_CHUNK_SIZE) }
    }, current)
  }

  private async saveFrom(id: string, source: () => Source | Promise<Source>, current = () => true): Promise<DownloadOutcome> {
    if (this.retired || this.jobs.has(id) || !current()) return 'cancelled'
    const job: Job = { cancelled: false, handle: null }
    const alive = () => !job.cancelled && !this.retired && current()
    this.jobs.set(id, job)
    this.states.set(id, { kind: 'downloading', received: 0 })
    this.changed()
    try {
      const prepared = source()
      const { file, read } = prepared instanceof Promise ? await prepared : prepared
      if (!alive()) return 'cancelled'
      job.handle = await window.codync.files.begin(file)
      if (!job.handle || !alive()) return 'cancelled'
      let offset = 0
      // The empty file still performs an authenticated read and verifies its digest.
      do {
        const bytes = await read(offset)
        if (!alive()) return 'cancelled'
        if (bytes.length) await window.codync.files.write(job.handle, offset, bytes)
        if (!alive()) return 'cancelled'
        offset += bytes.length
        this.states.set(id, { kind: 'downloading', received: offset })
        this.changed()
      } while (offset < file.size)
      if (!alive()) return 'cancelled'
      await window.codync.files.finish(job.handle)
      if (!alive()) return 'cancelled'
      this.states.set(id, { kind: 'saved' })
      return 'saved'
    } catch (error) {
      if (!alive()) return 'cancelled'
      this.states.set(id, { kind: 'failed', message: error instanceof Error ? error.message : String(error) })
      return 'failed'
    } finally {
      if (job.handle) await window.codync.files.cancel(job.handle).catch(console.error)
      if (this.jobs.get(id) === job) {
        this.jobs.delete(id)
        if (this.states.get(id)?.kind === 'downloading') this.states.delete(id)
        this.changed()
      }
    }
  }
}
