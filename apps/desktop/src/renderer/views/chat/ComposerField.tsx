import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type KeyboardEvent, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { Icon } from '../../components/Icon'
import { analytics } from '../../store/analytics'
import { drawnAs, drawPieces, editorText, replaceOffsets, selectionOffsets, selectOffsets, type ChipSkill } from './chip-editor'
import { composerEnter, pageUpFindsChatScrollable } from './composer-keyboard'
import { draftPieces } from './skill-chips'

export interface Caret {
  start: number
  end: number
}

/**
 * A message box's text field: it grows with its text up to eight lines. Return sends, Shift-Return adds a line, and
 * an input method's Return picks its candidate. `onKey` takes a key first (a menu's arrows, Escape) and says whether
 * it did. A `/<id>` of one of `skills` shows as a chip (skill-chips.ts) that the caret and Backspace treat as one
 * character; the draft itself stays plain text. `onCaret` hears where the caret is, as offsets in the draft.
 */
export function ComposerField({ field, value, placeholder, label, skills, onChange, onCaret, onSend, onKey, onPaste }: {
  field: RefObject<HTMLDivElement | null>
  value: string
  placeholder: string
  label: string
  skills: ReadonlyMap<string, ChipSkill>
  onChange: (text: string, caret: Caret | null) => void
  onCaret: (caret: Caret | null) => void
  onSend: () => void
  onKey?: (e: KeyboardEvent<HTMLDivElement>, inInputMethod: boolean, caret: Caret | null) => boolean
  onPaste?: (e: ClipboardEvent<HTMLDivElement>) => void
}) {
  const composing = useRef(false)
  const reportedPageUpScroll = useRef(false)
  const [icons, setIcons] = useState<HTMLElement[]>([])
  const ids = useMemo(() => new Set(skills.keys()), [skills])

  /** Draws `text` again if the element doesn't show it as it should, keeping the caret where it was in the draft. */
  const redraw = (text: string, caret: Caret | null) => {
    const root = field.current
    if (!root || composing.current) return
    const pieces = draftPieces(text, ids)
    if (editorText(root) === text && drawnAs(root, pieces)) return
    setIcons(drawPieces(root, pieces, skills))
    if (caret && root === root.ownerDocument.activeElement) selectOffsets(root, Math.min(caret.start, text.length), Math.min(caret.end, text.length))
  }

  // The draft changed from outside (a send, dictation, another window): draw it, the caret at its end.
  useLayoutEffect(() => {
    const root = field.current
    if (!root) return
    redraw(value, editorText(root) === value ? selectionOffsets(root) : { start: value.length, end: value.length })
  }, [value, skills])

  // Clicks, arrows and the like move the caret without any input.
  useEffect(() => {
    const changed = () => {
      const root = field.current
      if (root && root === root.ownerDocument.activeElement) onCaret(selectionOffsets(root))
    }
    document.addEventListener('selectionchange', changed)
    return () => document.removeEventListener('selectionchange', changed)
  }, [onCaret])

  const input = () => {
    const root = field.current
    if (!root || composing.current) return
    const text = editorText(root)
    const caret = selectionOffsets(root)
    redraw(text, caret)
    onChange(text, caret)
  }

  /** Copies what is selected as the draft's text: a chip as its `/<id>`, not the name it shows. */
  const copy = (e: ClipboardEvent<HTMLDivElement>, cut: boolean) => {
    const caret = selectionOffsets(e.currentTarget)
    if (!caret || caret.start === caret.end) return
    e.preventDefault()
    e.clipboardData.setData('text/plain', editorText(e.currentTarget).slice(caret.start, caret.end))
    if (cut) replaceOffsets(e.currentTarget, caret.start, caret.end, '')
  }

  return (
    <div className="composer-field">
      <div
        ref={field}
        className="composer-input"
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
          input()
        }}
        onInput={input}
        onKeyDown={(e) => {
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
          // Text only, so a chip comes from what it says rather than from copied markup.
          e.preventDefault()
          const caret = selectionOffsets(e.currentTarget)
          if (caret) replaceOffsets(e.currentTarget, caret.start, caret.end, e.clipboardData.getData('text/plain'))
        }}
        onCopy={(e) => copy(e, false)}
        onCut={(e) => copy(e, true)}
      />
      {icons.map((slot, i) => createPortal(<Icon name="book.pages" size={11} weight="medium" />, slot, String(i)))}
    </div>
  )
}
