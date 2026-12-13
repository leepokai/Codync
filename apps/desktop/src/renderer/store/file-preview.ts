import type { SharedFile } from '@shared/models'
import { readSharedFile } from '../../shared/files.ts'
import type { HostClient } from '../client/host-client'

export type Preview =
  | { kind: 'loading'; received: number }
  | { kind: 'pdf'; bytes: Uint8Array }
  | { kind: 'text'; text: string }
  /** `load`: the file didn't arrive whole; `content`: it did, but it can't be shown (not a PDF, not UTF-8). */
  | { kind: 'failed'; error: 'load'; message: string }
  | { kind: 'failed'; error: 'content' }

/** A shared file's bytes, read and checked, as the preview shows them. `cancelled` stops further reads and returns null. */
export async function loadPreview(
  client: HostClient,
  entryId: string,
  file: SharedFile,
  cancelled: () => boolean,
  progress: (received: number) => void,
): Promise<Preview | null> {
  let bytes: Uint8Array
  try {
    bytes = await readSharedFile(file, async (offset) => {
      if (cancelled()) throw new Error('cancelled')
      progress(offset)
      return client.readFile(entryId, file.id, offset)
    })
  } catch (error) {
    return cancelled() ? null : { kind: 'failed', error: 'load', message: error instanceof Error ? error.message : String(error) }
  }
  return cancelled() ? null : previewContent(file, bytes)
}

export function previewContent(file: SharedFile, bytes: Uint8Array): Preview {
  // The name only says what to try: the content has to agree.
  if (file.preview === 'pdf') {
    return new TextDecoder('latin1').decode(bytes.subarray(0, 5)) === '%PDF-' ? { kind: 'pdf', bytes } : { kind: 'failed', error: 'content' }
  }
  try {
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes)
    return text.includes('\0') ? { kind: 'failed', error: 'content' } : { kind: 'text', text }
  } catch {
    return { kind: 'failed', error: 'content' }
  }
}
