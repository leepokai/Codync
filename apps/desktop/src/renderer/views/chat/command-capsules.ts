// A `/` typed anywhere in the message box, and the commands it leaves behind as capsules. The draft stays plain text:
// a capsule is the `/<name>` the host already reads (host/src/market/skills.rs `expand_command`), drawn as one token
// wherever the command acts (docs/design/visual-language.md, "Slash commands"). The iPhone (SlashCommands.swift),
// Android and the terminal UI find a `/` with the same rule.

/** A selection in the draft, as offsets in its text; `start === end` is the caret. */
export interface Caret {
  start: number
  end: number
}

/**
 * Where a capsule's command acts, so where it is drawn: `codync` (Codync's skill) anywhere, and later skills still count
 * after it; `agentSkill` (the agent's own skill the host hands over by file) anywhere, but leading the message it goes
 * to the agent as typed, so nothing after it counts; `start` (any other command) only leading the message.
 */
export type CapsuleReach = 'codync' | 'agentSkill' | 'start'

/** What a capsule shows: its source's symbol, its command's title, and its one-line description on hover. */
export interface Capsule {
  icon: string
  title: string
  detail: string
  reach: CapsuleReach
}

/** The commands drawn as capsules, by name. */
export type Capsules = ReadonlyMap<string, Capsule>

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

/** What goes in place of `trigger`'s `/partial` to pick command `name`: its `/<name>`, and a space unless one follows. */
export function commandInsert(draft: string, trigger: SlashTrigger, name: string): string {
  return /\s/.test(draft[trigger.end] ?? '') ? `/${name}` : `/${name} `
}

export type DraftPiece = { kind: 'text'; text: string } | { kind: 'capsule'; name: string; text: string }

/**
 * The draft as runs of text and capsules: a `/<name>` of one of `capsules` that starts the draft or follows whitespace
 * and ends at whitespace or the draft's end, where its command acts. A capsule's `text` is what it sends, so the pieces
 * join back into the draft. Leading the draft any command is one; later in the text only a skill, and only after no
 * command or Codync's skill: the host sends a message led by another command as typed (host/src/market/asked.rs
 * `asked_ids`), so a draft led by a `/name` it doesn't know has none.
 */
export function draftPieces(draft: string, capsules: Capsules): DraftPiece[] {
  const leading = /^\/(\S*)/.exec(draft)?.[1]
  const lead = leading === undefined ? undefined : capsules.get(leading)
  if (leading !== undefined && !lead) return [{ kind: 'text', text: draft }]
  const laterCount = !lead || lead.reach === 'codync'
  const pieces: DraftPiece[] = []
  let from = 0
  for (const m of draft.matchAll(/(?<=^|\s)\/(\S+)/g)) {
    const capsule = capsules.get(m[1]!)
    if (!capsule || (m.index > 0 && (!laterCount || capsule.reach === 'start'))) continue
    if (m.index > from) pieces.push({ kind: 'text', text: draft.slice(from, m.index) })
    pieces.push({ kind: 'capsule', name: m[1]!, text: m[0] })
    from = m.index + m[0].length
  }
  if (from < draft.length) pieces.push({ kind: 'text', text: draft.slice(from) })
  return pieces
}

/**
 * Where a capsule the edit from `before` to `after` took out stood, if it took one out. Only a shorter draft counts:
 * typing on past a name (`/plan` to `/plan-`) unmakes its capsule without taking anything out.
 */
export function removedCapsule(before: string, after: string, capsules: Capsules): 'start' | 'text' | null {
  if (after.length >= before.length) return null
  const was = draftPieces(before, capsules), now = draftPieces(after, capsules)
  const count = (pieces: DraftPiece[]) => pieces.filter((p) => p.kind === 'capsule').length
  if (count(now) >= count(was)) return null
  return was[0]?.kind === 'capsule' && now[0]?.kind !== 'capsule' ? 'start' : 'text'
}

/**
 * A sent message's pieces: the draft's, except in one the host or an outside app wrote, where only a command starting it
 * counts (host/src/market/skills.rs `Words`).
 */
export function sentPieces(text: string, capsules: Capsules, written: boolean): DraftPiece[] {
  if (!written) return draftPieces(text, capsules)
  const lead = /^\S*/.exec(text)![0]
  const rest = text.slice(lead.length)
  return [...draftPieces(lead, capsules), ...(rest ? [{ kind: 'text' as const, text: rest }] : [])]
}

/** What a capsule shows: its source's symbol, its command's title, and its description (else its title) on hover. */
export function capsuleShows(name: string, capsule: Capsule | undefined): { icon: string; name: string; tooltip: string } {
  const title = capsule?.title || name
  return { icon: capsule?.icon ?? 'terminal', name: title, tooltip: capsule?.detail || title }
}

/** The part of a DOM node the box's text is read from (a `Node`, or a stand-in in tests). */
export interface NodeLike {
  nodeType: number
  nodeName: string
  textContent: string | null
  childNodes: ArrayLike<NodeLike>
  /** A capsule's `data-command`. */
  dataset?: { command?: string }
}

const TEXT_NODE = 3

/**
 * The text `nodes` hold: a capsule is its `/<name>`, a line break a newline, a block (an editor may wrap a line in a `div`)
 * a newline before it unless it comes first. A line break that ends the list draws no line of its own (the editor
 * keeps one there so an empty last line shows), so it adds nothing.
 */
export function nodesText(nodes: ArrayLike<NodeLike>): string {
  let text = ''
  for (let i = 0; i < nodes.length; i++) {
    const node = nodes[i]!
    if (node.nodeType === TEXT_NODE) text += node.textContent ?? ''
    else if (node.dataset?.command) text += `/${node.dataset.command}`
    else if (node.nodeName === 'BR') text += i === nodes.length - 1 ? '' : '\n'
    else if (node.nodeName === 'DIV' || node.nodeName === 'P') text += (i > 0 ? '\n' : '') + nodesText(node.childNodes)
    else text += nodesText(node.childNodes)
  }
  return text
}
