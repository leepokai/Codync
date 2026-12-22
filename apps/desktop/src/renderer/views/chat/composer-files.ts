import type { PickedFile } from '@shared/ipc'

/** The files' contents; one that can't be read (a copied folder) is left out instead of failing the rest. */
export async function readPicked(files: File[]): Promise<PickedFile[]> {
  const read = await Promise.all(
    files.map((f) => f.arrayBuffer().then((b) => ({ name: f.name || `pasted-${Date.now()}.png`, data: new Uint8Array(b) }), () => null)),
  )
  return read.filter((f) => f !== null)
}

/**
 * What a paste into a message box does: `text` leaves it to the field; `files` attaches them and nothing goes into
 * the field; `both` attaches the files and the field still takes the text. A clipboard with `Files` and text but no
 * files in the event is a file copied in Finder or Explorer, whose text is its name: the field takes that name.
 */
export type PasteAction = 'text' | 'files' | 'both'

export function pasteAction(types: readonly string[], heldFiles: number, text: string): PasteAction {
  if (!types.includes('Files')) return 'text'
  if (heldFiles === 0) return types.includes('text/plain') ? 'text' : 'files'
  return text ? 'both' : 'files'
}

/** Whether `text`, pasted at `at`, is in the field's text there: a mixed paste kept its text (`\r\n` reads as `\n`). */
export function pastedTextKept(fieldText: string, at: number, text: string): boolean {
  const pasted = text.replaceAll('\r\n', '\n')
  return fieldText.slice(at, at + pasted.length) === pasted
}

/**
 * ⌘V with files: the computer's own clipboard (real names and contents) when it has them, else the files the
 * paste event held. `held` must be taken while the event runs: its clipboard data is empty once it ends.
 */
export async function pastedFiles(fromComputer: () => Promise<PickedFile[]>, held: File[]): Promise<PickedFile[]> {
  const picked = await fromComputer().catch(() => [])
  return picked.length ? picked : readPicked(held)
}
