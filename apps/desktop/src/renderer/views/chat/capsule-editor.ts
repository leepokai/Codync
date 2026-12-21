// The message box's editable element: draws the draft's pieces (text, command capsules) into it and maps the caret
// between the element and offsets in the draft's text. A capsule is `contenteditable=false`, so the caret steps over it
// whole and Backspace takes it whole; it counts as its `/<name>` in offsets. Pure rules: command-capsules.ts.
import { capsuleShows, nodesText, type Capsules, type Caret, type DraftPiece, type NodeLike } from './command-capsules'

/** Where a drawn capsule's symbol goes, and which symbol. */
export interface IconSlot {
  slot: HTMLElement
  icon: string
}

/** The draft the element holds. */
export function editorText(root: HTMLElement): string {
  return nodesText(root.childNodes as unknown as ArrayLike<NodeLike>)
}

/** Whether the element already holds exactly `pieces`, drawn the way `drawPieces` draws them with `capsules`. */
export function drawnAs(root: HTMLElement, pieces: DraftPiece[], capsules: Capsules): boolean {
  const nodes = [...root.childNodes]
  const tail = pieces.at(-1)?.kind === 'text' && pieces.at(-1)!.text.endsWith('\n')
  if (nodes.length !== pieces.length + (tail ? 1 : 0)) return false
  if (tail && !(nodes.at(-1) instanceof HTMLBRElement)) return false
  return pieces.every((piece, i) => {
    const node = nodes[i]
    if (piece.kind === 'text') return node instanceof Text && node.data === piece.text
    const shown = capsuleShows(piece.name, capsules.get(piece.name))
    return node instanceof HTMLElement && node.dataset.command === piece.name && node.dataset.icon === shown.icon && node.title === shown.tooltip && node.lastChild?.textContent === shown.name
  })
}

/**
 * Draws `pieces` into the element: text as text, a command as a capsule with an empty `.command-capsule-icon` for its
 * symbol, and a line break after a final newline so the empty last line shows. Returns each capsule's symbol slot.
 */
export function drawPieces(root: HTMLElement, pieces: DraftPiece[], capsules: Capsules): IconSlot[] {
  const icons: IconSlot[] = []
  const nodes = pieces.map((piece) => {
    if (piece.kind === 'text') return document.createTextNode(piece.text)
    const shown = capsuleShows(piece.name, capsules.get(piece.name))
    const capsule = document.createElement('span')
    capsule.className = 'command-capsule tw:inline tw:[padding:2px_5px] tw:[margin:0_1px] tw:[border-radius:var(--radius-xs)] tw:bg-field tw:text-text tw:font-medium tw:whitespace-nowrap tw:cursor-default tw:[user-select:all]'
    capsule.contentEditable = 'false'
    capsule.dataset.command = piece.name
    capsule.dataset.icon = shown.icon
    capsule.title = shown.tooltip
    const slot = document.createElement('span')
    slot.className = 'command-capsule-icon tw:inline-flex tw:items-center tw:[height:1em] tw:[vertical-align:-0.12em] tw:[margin-right:3px] tw:text-secondary'
    const name = document.createElement('span')
    name.textContent = shown.name
    capsule.append(slot, name)
    icons.push({ slot, icon: shown.icon })
    return capsule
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

/** Where the draft's `offset` is in the element, never inside a capsule. */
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
