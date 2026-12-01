// The message box's editable element: draws the draft's pieces (text, skill chips) into it and maps the caret between
// the element and offsets in the draft's text. A chip is `contenteditable=false`, so the caret steps over it whole and
// Backspace takes it whole; it counts as its `/<id>` in offsets. Pure rules: skill-chips.ts.
import { nodesText, type Caret, type ChipSkill, type DraftPiece, type NodeLike } from './skill-chips'

/** The draft the element holds. */
export function editorText(root: HTMLElement): string {
  return nodesText(root.childNodes as unknown as ArrayLike<NodeLike>)
}

/** Whether the element already holds exactly `pieces`, drawn the way `drawPieces` draws them with `skills`. */
export function drawnAs(root: HTMLElement, pieces: DraftPiece[], skills: ReadonlyMap<string, ChipSkill>): boolean {
  const nodes = [...root.childNodes]
  const tail = pieces.at(-1)?.kind === 'text' && pieces.at(-1)!.text.endsWith('\n')
  if (nodes.length !== pieces.length + (tail ? 1 : 0)) return false
  if (tail && !(nodes.at(-1) instanceof HTMLBRElement)) return false
  return pieces.every((piece, i) => {
    const node = nodes[i]
    if (piece.kind === 'text') return node instanceof Text && node.data === piece.text
    const shown = chipShows(piece.id, skills.get(piece.id))
    return node instanceof HTMLElement && node.dataset.skill === piece.id && node.title === shown.tooltip && node.lastChild?.textContent === shown.name
  })
}

/** A chip's name and hover text. */
function chipShows(id: string, skill: ChipSkill | undefined): { name: string; tooltip: string } {
  return { name: skill?.title || id, tooltip: skill?.detail || skill?.title || id }
}

/**
 * Draws `pieces` into the element: text as text, a skill as a chip with an empty `.skill-chip-icon` for its symbol, and a
 * line break after a final newline so the empty last line shows. Returns each chip's icon slot.
 */
export function drawPieces(root: HTMLElement, pieces: DraftPiece[], skills: ReadonlyMap<string, ChipSkill>): HTMLElement[] {
  const icons: HTMLElement[] = []
  const nodes = pieces.map((piece) => {
    if (piece.kind === 'text') return document.createTextNode(piece.text)
    const shown = chipShows(piece.id, skills.get(piece.id))
    const chip = document.createElement('span')
    chip.className = 'skill-chip'
    chip.contentEditable = 'false'
    chip.dataset.skill = piece.id
    chip.title = shown.tooltip
    const icon = document.createElement('span')
    icon.className = 'skill-chip-icon'
    const name = document.createElement('span')
    name.textContent = shown.name
    chip.append(icon, name)
    icons.push(icon)
    return chip
  })
  const last = pieces.at(-1)
  if (last?.kind === 'text' && last.text.endsWith('\n')) {
    nodes.push(document.createElement('br'))
  }
  root.replaceChildren(...nodes)
  return icons
}

/** The selection's start and end as offsets in the draft, or null while it is outside the element. */
export function selectionOffsets(root: HTMLElement): Caret | null {
  const selection = root.ownerDocument.getSelection()
  if (!selection?.rangeCount) return null
  const range = selection.getRangeAt(0)
  if (!root.contains(range.startContainer) || !root.contains(range.endContainer)) return null
  const upTo = (node: Node, offset: number) => {
    const before = root.ownerDocument.createRange()
    before.setStart(root, 0)
    before.setEnd(node, offset)
    // Something after what came before the caret: a line break just before it is a newline, not the last one.
    const after = root.ownerDocument.createTextNode('.')
    return nodesText([...before.cloneContents().childNodes, after] as unknown as ArrayLike<NodeLike>).length - 1
  }
  return { start: upTo(range.startContainer, range.startOffset), end: upTo(range.endContainer, range.endOffset) }
}

/** Where the draft's `offset` is in the element, never inside a chip. */
function position(root: HTMLElement, offset: number): { node: Node; offset: number } {
  let left = offset
  const nodes = [...root.childNodes]
  for (const [i, node] of nodes.entries()) {
    const length = node instanceof HTMLBRElement ? (i === nodes.length - 1 ? 0 : 1) : nodesText([node as unknown as NodeLike]).length
    if (node instanceof Text && left <= length) return { node, offset: left }
    if (left < length || (left === length && !(node instanceof Text))) return { node: root, offset: left === 0 ? i : i + 1 }
    left -= length
  }
  return { node: root, offset: nodes.length }
}

/** Selects the draft's `start` to `end` in the element. */
export function selectOffsets(root: HTMLElement, start: number, end = start) {
  const selection = root.ownerDocument.getSelection()
  if (!selection) return
  const from = position(root, start)
  const to = position(root, end)
  selection.setBaseAndExtent(from.node, from.offset, to.node, to.offset)
}

/**
 * Replaces the draft's `start` to `end` with `text` the way typing would, so the field hears it as input. Nothing to
 * replace with nothing is no edit (a `delete` there would take the character before the caret).
 */
export function replaceOffsets(root: HTMLElement, start: number, end: number, text: string) {
  if (start === end && !text) return
  root.focus({ preventScroll: true })
  selectOffsets(root, start, end)
  // `insertText` is deprecated but still the one way to edit a contenteditable that keeps the undo stack.
  if (text) root.ownerDocument.execCommand('insertText', false, text)
  else root.ownerDocument.execCommand('delete')
}
