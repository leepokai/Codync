import { isBelow } from '../../../shared/compat.ts'
import type { ImportNote } from '../../store/memory-store'

/** The first host with the memory edit methods (`editMemoryLine`, `saveMemoryFile`, …). */
const MEMORY_EDIT_HOST = '2.58.3'

/** Whether the computer's host takes the user's memory edits; an older one has no such methods, so nothing offers them. */
export const canEditMemory = (hostVersion: string | undefined) => !!hostVersion && !isBelow(hostVersion, MEMORY_EDIT_HOST)

// What the memory editors work out without the host: a note's size, what a save's warnings say, and how the Claude
// Code import lists its notes. English text here; the views translate it.

/** The most tokens a note should hold (`codync_mem::files::FILE_CAP`). */
export const NOTE_CAP = 2000

/** Estimated tokens (`codync_mem::tokens::estimate`): one per CJK character, one per four others. */
export function estimateTokens(text: string): number {
  let cjk = 0
  let other = 0
  for (const ch of text) {
    if (isCjk(ch.codePointAt(0) ?? 0)) cjk++
    else other++
  }
  return cjk + Math.ceil(other / 4)
}

function isCjk(c: number) {
  return (c >= 0x1100 && c <= 0x11ff) || (c >= 0x2e80 && c <= 0x2fdf) || (c >= 0x3000 && c <= 0x31ff)
    || (c >= 0x3400 && c <= 0x4dbf) || (c >= 0x4e00 && c <= 0x9fff) || (c >= 0xac00 && c <= 0xd7af)
    || (c >= 0xf900 && c <= 0xfaff) || (c >= 0xff00 && c <= 0xffef) || (c >= 0x20000 && c <= 0x3ffff)
}

/** A note's size as the host counts it: the file it writes (`codync_mem::files::compose_note`). */
export const noteTokens = (description: string, body: string) =>
  estimateTokens(`---\ndescription: ${description.split(/\s+/).filter(Boolean).join(' ')}\n---\n\n${body.trimEnd()}\n`)

const WARNINGS: Record<string, string> = {
  full: 'Saved. MEMORY.md is over its size; dreaming will move detail into notes.',
  too_long: 'Saved. This line is long for MEMORY.md.',
  file_too_long: 'Saved. This note is over 2,000 tokens.',
}

/** What a save's `warnings` tell the user, one sentence each. */
export const warningTexts = (warnings: string[] | undefined) => (warnings ?? []).flatMap((w) => WARNINGS[w] ?? [])

/** The import sheet's groups, in this order, with their headings. */
const TYPES: [string, string][] = [['feedback', 'Feedback'], ['project', 'Project'], ['reference', 'Reference'], ['user', 'About you']]

/** A source's notes by type, empty groups left out. */
export const importGroups = (notes: ImportNote[]) =>
  TYPES.map(([type, title]) => ({ type, title, notes: notes.filter((n) => n.type === type) })).filter((g) => g.notes.length)

/** Picked at first: all but what came in before, and what is about the user while the bot doesn't remember that. */
export const pickedAtFirst = (note: ImportNote, rememberPerson: boolean) => !note.imported && (rememberPerson || note.type !== 'user')

/** The key of a note across sources. */
export const importKey = (folder: string, file: string) => `${folder}\n${file}`

/** Why `importMemory` skipped a note, for the user. */
export function skipReason(reason: string) {
  switch (reason) {
    case 'secret': case 'instruction': case 'hidden': case 'prompt_link': return 'Refused by the safety check'
    case 'exists': return 'A note with that name exists'
    case 'about_you': return "This bot doesn't use what your bots share"
    default: return "Couldn't import"
  }
}
