import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { CommandIcon } from './CommandIcon'
import { analytics } from '../../store/analytics'
import { drawnAs, drawPieces, editorText, replaceOffsets, selectionOffsets, selectOffsets, type IconSlot } from './capsule-editor'
import { EditHistory, type Snapshot } from './composer-history'
import { composerEnter, pageUpFindsChatScrollable } from './composer-keyboard'
import { draftPieces, type Capsules, type Caret } from './command-capsules'

/**
 * A message box's text field: it grows with its text up to eight lines. Return sends, Shift-Return adds a line, and
 * an input method's Return picks its candidate. `onKey` takes a key first (a menu's arrows, Escape) and says whether
 * it did. A `/<name>` of one of `capsules` shows as a capsule (command-capsules.ts) that the caret and Backspace treat
 * as one character; the draft itself stays plain text. `onCaret` hears where the caret is, as offsets in the draft. Undo and
 * Redo step through the box's own history (composer-history.ts).
 */
export function ComposerField({ field, value, placeholder, label, capsules, onChange, onCaret, onSend, onKey, onPaste }: {
  field: RefObject<HTMLDivElement | null>
  value: string
  placeholder: string
  label: string
  capsules: Capsules
  onChange: (text: string, caret: Caret | null) => void
  onCaret: (caret: Caret | null) => void
  onSend: () => void
  onKey?: (e: KeyboardEvent<HTMLDivElement>, inInputMethod: boolean, caret: Caret | null) => boolean
  onPaste?: (e: ClipboardEvent<HTMLDivElement>) => void
}) {
  const composing = useRef(false)
  const reportedPageUpScroll = useRef(false)
  const [icons, setIcons] = useState<IconSlot[]>([])
  const history = useRef(new EditHistory())
  /** What the box showed after its last edit, and where the caret has been since: an edit's "before". */
  const shown = useRef<Snapshot>({ text: value, caret: { start: value.length, end: value.length } })

  /** Draws `text` again if the element doesn't show it as it should, keeping the caret where it was in the draft. */
  const redraw = (text: string, caret: Caret | null) => {
    const root = field.current
    if (!root || composing.current) return
    const pieces = draftPieces(text, capsules)
    if (editorText(root) === text && drawnAs(root, pieces, capsules)) return
    setIcons(drawPieces(root, pieces, capsules))
    if (caret && root === root.ownerDocument.activeElement) selectOffsets(root, Math.min(caret.start, text.length), Math.min(caret.end, text.length))
  }

  // The draft changed from outside (a send, dictation, another window): draw it, the caret at its end, and start the
  // history over. A new command list draws its capsules again.
  useLayoutEffect(() => {
    const root = field.current
    if (!root) return
    const own = editorText(root) === value
    const caret = own ? selectionOffsets(root) : { start: value.length, end: value.length }
    redraw(value, caret)
    if (own) return
    history.current.clear()
    shown.current = { text: value, caret: caret ?? { start: value.length, end: value.length } }
  }, [value, capsules])

  // Clicks, arrows and the like move the caret without any input.
  useEffect(() => {
    const changed = () => {
      const root = field.current
      if (!root || root !== root.ownerDocument.activeElement) return
      const caret = selectionOffsets(root)
      if (caret && !composing.current) shown.current = { ...shown.current, caret }
      onCaret(caret)
    }
    document.addEventListener('selectionchange', changed)
    return () => document.removeEventListener('selectionchange', changed)
  }, [onCaret])

  /** The box now holds `text` with `caret`: draw its capsules and tell the composer. */
  const show = (text: string, caret: Caret | null) => {
    redraw(text, caret)
    shown.current = { text, caret: caret ?? { start: text.length, end: text.length } }
    onChange(text, caret)
  }

  /** `typed`: what a key typed, which joins the letters before it in one undo step. */
  const input = (typed: string | null) => {
    const root = field.current
    if (!root || composing.current) return
    const text = editorText(root)
    if (text !== shown.current.text) history.current.record(shown.current, typed)
    show(text, selectionOffsets(root))
  }

  /** Undo or redo one step; returns whether there was one. */
  const travel = (way: 'undo' | 'redo'): boolean => {
    const root = field.current
    if (!root) return false
    const current = { text: editorText(root), caret: selectionOffsets(root) ?? shown.current.caret }
    const to = way === 'undo' ? history.current.undo(current) : history.current.redo(current)
    if (!to) return false
    root.focus({ preventScroll: true })
    show(to.text, to.caret)
    return true
  }

  // The Edit menu's Undo and Redo reach the box as input; the box takes them (its keys are handled in onKeyDown).
  useEffect(() => {
    const root = field.current
    if (!root) return
    const onHistory = (e: InputEvent) => {
      if (e.inputType !== 'historyUndo' && e.inputType !== 'historyRedo') return
      e.preventDefault()
      travel(e.inputType === 'historyUndo' ? 'undo' : 'redo')
    }
    root.addEventListener('beforeinput', onHistory)
    return () => root.removeEventListener('beforeinput', onHistory)
  })

  /** Copies what is selected as the draft's text: a capsule as its `/<name>`, not the name it shows. */
  const copy = (e: ClipboardEvent<HTMLDivElement>, cut: boolean) => {
    const caret = selectionOffsets(e.currentTarget)
    if (!caret || caret.start === caret.end) return
    e.preventDefault()
    e.clipboardData.setData('text/plain', editorText(e.currentTarget).slice(caret.start, caret.end))
    if (cut) replaceOffsets(e.currentTarget, caret.start, caret.end, '')
  }

  return (
    <div className="composer-field tw:flex-1 tw:min-w-0 tw:relative tw:overflow-clip">
      <div
        ref={field}
        className="composer-input tw:block tw:w-full tw:[min-height:calc(var(--line)_+_10px)] tw:[max-height:calc(var(--line)_*_8_+_10px)] tw:overflow-y-auto tw:[font-size:var(--conversation)] tw:[line-height:var(--line)] tw:[padding:5px_0] tw:text-text tw:whitespace-pre-wrap tw:[overflow-wrap:break-word] tw:outline-none tw:select-text tw:[cursor:text]"
        contentEditable="plaintext-only"
        suppressContentEditableWarning
        role="textbox"
        aria-multiline
        aria-label={label}
        aria-placeholder={placeholder}
        data-placeholder={placeholder}
        data-value={value}
        aria-keyshortcuts="Enter Shift+Enter"
        spellCheck
        onCompositionStart={() => { composing.current = true }}
        onCompositionEnd={() => {
          composing.current = false
          input(null)
        }}
        onInput={(e) => {
          const typed = e.nativeEvent as InputEvent
          input(typed.inputType === 'insertText' ? typed.data : null)
        }}
        onKeyDown={(e) => {
          const way = historyKey(e)
          if (way && !composing.current) {
            e.preventDefault()
            travel(way)
            return
          }
          if (!reportedPageUpScroll.current && pageUpFindsChatScrollable(e.key, e.currentTarget.closest('.chat-view'))) {
            reportedPageUpScroll.current = true
            analytics.track({ event: 'composer_pageup_scrolled_chat' })
          }
          const isComposing = composing.current || e.nativeEvent.isComposing
          if (onKey?.(e, isComposing || e.keyCode === 229, selectionOffsets(e.currentTarget))) return
          const action = composerEnter({ key: e.key, shiftKey: e.shiftKey, altKey: e.altKey, repeat: e.repeat, isComposing, keyCode: e.keyCode })
          if (e.key === 'Enter' && e.repeat && !e.shiftKey && !e.altKey) e.preventDefault()
          if (action === 'send') {
            e.preventDefault()
            onSend()
          } else if (action === 'newline') {
            // A newline in the text itself: the element's own Return would start a block.
            e.preventDefault()
            const caret = selectionOffsets(e.currentTarget)
            if (caret) replaceOffsets(e.currentTarget, caret.start, caret.end, '\n')
          }
        }}
        onPaste={(e) => {
          onPaste?.(e)
          if (e.defaultPrevented) return
          // Text only, so a capsule comes from what it says rather than from copied markup.
          e.preventDefault()
          const caret = selectionOffsets(e.currentTarget)
          const text = e.clipboardData.getData('text/plain')
          if (caret && text) replaceOffsets(e.currentTarget, caret.start, caret.end, text)
        }}
        onCopy={(e) => copy(e, false)}
        onCut={(e) => copy(e, true)}
      />
      {icons.map(({ slot, icon }, i) => createPortal(<CommandIcon icon={icon} size={11} weight="medium" />, slot, String(i)))}
    </div>
  )
}

/** Undo (⌘Z, Ctrl+Z) or Redo (⇧⌘Z, Ctrl+Shift+Z, Ctrl+Y) on a key, or null. */
function historyKey(e: KeyboardEvent<HTMLElement>): 'undo' | 'redo' | null {
  if (!(e.metaKey || e.ctrlKey) || e.altKey) return null
  const key = e.key.toLowerCase()
  if (key === 'z') return e.shiftKey ? 'redo' : 'undo'
  return key === 'y' && e.ctrlKey && !e.shiftKey ? 'redo' : null
}
