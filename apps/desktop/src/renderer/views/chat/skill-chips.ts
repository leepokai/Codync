// A `/` typed anywhere in the message box, and the skills it leaves behind as chips. The draft stays plain text:
// a chip is the `/<skill id>` the host already reads (host/src/market/skills.rs `expand_command`), drawn as one token.
// The iPhone (SlashCommands.swift), Android and the terminal UI find a `/` with the same rule.

/** A selection in the draft, as offsets in its text; `start === end` is the caret. */
export interface Caret {
  start: number
  end: number
}

/** What a chip shows: its skill's name, and its one-line description on hover; and whose skill it is. */
export interface ChipSkill {
  title: string
  detail: string
  /**
   * Codync's skill counts anywhere; one of the agent's own starting a message is a chip too, but goes to the agent as
   * typed, so no skill after it counts.
   */
  source: 'codync' | 'agent'
}

/** The skills drawn as chips, by id. */
export type ChipSkills = ReadonlyMap<string, ChipSkill>

/**
 * Where a `/` list may show (the phones' `SlashPlace`): a draft that is just `/partial` lists every command; mid-text only
 * skills, since the others work only at the start of a message.
 */
export type SlashPlace = 'wholeDraft' | 'midText'

/** A `/partial` the caret sits at the end of: `start` is the `/`, `end` the caret. */
export interface SlashTrigger {
  start: number
  end: number
  /** What follows the `/`, up to the caret. */
  query: string
  place: SlashPlace
}

/**
 * The `/partial` ending at `caret`, if one is being typed: its `/` starts the draft or follows whitespace (so a URL's
 * or `and/or`'s doesn't count), nothing but non-space runs from it to the caret, and the caret ends that word.
 */
export function slashTrigger(draft: string, caret: number): SlashTrigger | null {
  if (caret < 1 || caret > draft.length || /\S/.test(draft[caret] ?? ' ')) return null
  const word = /(?:^|\s)(\/\S*)$/.exec(draft.slice(0, caret))
  if (!word) return null
  const start = caret - word[1]!.length
  const place: SlashPlace = start === 0 && caret === draft.length ? 'wholeDraft' : 'midText'
  return { start, end: caret, query: draft.slice(start + 1, caret), place }
}

/** What goes in place of `trigger`'s `/partial` to pick skill `id`: its `/<id>`, and a space unless one follows. */
export function skillInsert(draft: string, trigger: SlashTrigger, id: string): string {
  return /\s/.test(draft[trigger.end] ?? '') ? `/${id}` : `/${id} `
}

export type DraftPiece = { kind: 'text'; text: string } | { kind: 'skill'; id: string; text: string }

/**
 * The draft as runs of text and skill chips: a `/<id>` of one of `skills` that starts the draft or follows whitespace
 * and ends at whitespace or the draft's end. A chip's `text` is what it sends, so the pieces join back into the draft.
 * A draft that starts with another `/name` (the agent's own command) has none, and one that starts with the agent's own
 * skill only that chip: the host sends both as typed (host/src/market/asked.rs `asked_ids`).
 */
export function draftPieces(draft: string, skills: ChipSkills): DraftPiece[] {
  const leading = /^\/(\S*)/.exec(draft)?.[1]
  const lead = leading === undefined ? undefined : skills.get(leading)?.source
  if (leading !== undefined && lead === 'agent') {
    const rest = draft.slice(leading.length + 1)
    return [{ kind: 'skill', id: leading, text: `/${leading}` }, ...(rest ? [{ kind: 'text' as const, text: rest }] : [])]
  }
  if (leading !== undefined && lead !== 'codync') return [{ kind: 'text', text: draft }]
  const pieces: DraftPiece[] = []
  let from = 0
  for (const m of draft.matchAll(/(?<=^|\s)\/(\S+)/g)) {
    if (!skills.has(m[1]!)) continue
    if (m.index > from) pieces.push({ kind: 'text', text: draft.slice(from, m.index) })
    pieces.push({ kind: 'skill', id: m[1]!, text: m[0] })
    from = m.index + m[0].length
  }
  if (from < draft.length) pieces.push({ kind: 'text', text: draft.slice(from) })
  return pieces
}

/** Where a chip the edit from `before` to `after` took out stood, if it took one out. */
export function removedChip(before: string, after: string, skills: ChipSkills): 'start' | 'text' | null {
  const was = draftPieces(before, skills), now = draftPieces(after, skills)
  const chips = (pieces: DraftPiece[]) => pieces.filter((p) => p.kind === 'skill').length
  if (chips(now) >= chips(was)) return null
  return was[0]?.kind === 'skill' && now[0]?.kind !== 'skill' ? 'start' : 'text'
}

/**
 * A sent message's pieces: the draft's, except in one the host or an outside app wrote, where only a skill starting it
 * counts (host/src/market/skills.rs `Words`).
 */
export function sentPieces(text: string, skills: ChipSkills, written: boolean): DraftPiece[] {
  if (!written) return draftPieces(text, skills)
  const lead = /^\S*/.exec(text)![0]
  const rest = text.slice(lead.length)
  return [...draftPieces(lead, skills), ...(rest ? [{ kind: 'text' as const, text: rest }] : [])]
}

/** What a chip shows: its skill's name, and its description (else its name) on hover. */
export function chipShows(id: string, skill: ChipSkill | undefined): { name: string; tooltip: string } {
  return { name: skill?.title || id, tooltip: skill?.detail || skill?.title || id }
}

/** The part of a DOM node the box's text is read from (a `Node`, or a stand-in in tests). */
export interface NodeLike {
  nodeType: number
  nodeName: string
  textContent: string | null
  childNodes: ArrayLike<NodeLike>
  /** A chip's `data-skill`. */
  dataset?: { skill?: string }
}

const TEXT_NODE = 3

/**
 * The text `nodes` hold: a chip is its `/<id>`, a line break a newline, a block (an editor may wrap a line in a `div`)
 * a newline before it unless it comes first. A line break that ends the list draws no line of its own (the editor
 * keeps one there so an empty last line shows), so it adds nothing.
 */
export function nodesText(nodes: ArrayLike<NodeLike>): string {
  let text = ''
  for (let i = 0; i < nodes.length; i++) {
    const node = nodes[i]!
    if (node.nodeType === TEXT_NODE) text += node.textContent ?? ''
    else if (node.dataset?.skill) text += `/${node.dataset.skill}`
    else if (node.nodeName === 'BR') text += i === nodes.length - 1 ? '' : '\n'
    else if (node.nodeName === 'DIV' || node.nodeName === 'P') text += (i > 0 ? '\n' : '') + nodesText(node.childNodes)
    else text += nodesText(node.childNodes)
  }
  return text
}
