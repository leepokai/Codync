import { useEffect, useState } from 'react'
import type { TextMenuAction } from '@shared/analytics'
import type { TextMenuTarget } from '@shared/ipc'
import { AnchoredMenu } from '../components/Menu'
import { borrowFocus } from '../lib/borrow-focus'
import { analytics } from '../store/analytics'
import { terminalMenuItems, textMenuItems } from './text-menu'

/** Puts `word` in the misspelled one's place, which the right-click selected: one typed edit, so Undo takes it back. */
function replaceSelected(misspelled: string, word: string) {
  const selected = window.getSelection()?.toString() ?? ''
  if (!selected.includes(misspelled)) return false
  // `insertText` is deprecated but still the one way to edit any field and keep its undo stack.
  return document.execCommand('insertText', false, selected.replace(misspelled, () => word))
}

/**
 * The right-click menu of every text field in the window. The main process tells what the click found
 * (`main/text-menu.ts`); what is picked acts on the field once it has the focus back. A terminal's offers Copy (what is
 * selected in it) and Paste.
 */
export function TextMenu() {
  const [at, setAt] = useState<{ target: TextMenuTarget; field: HTMLElement } | null>(null)
  const [open, setOpen] = useState(false)
  useEffect(() => window.codync.textMenu.onOpen((target) => {
    const field = document.activeElement
    if (!(field instanceof HTMLElement)) return
    borrowFocus(field, '.text-menu')
    setAt({ target, field })
    setOpen(true)
  }), [])
  if (!at) return null
  const { target, field } = at
  const giveFocusBack = async () => {
    // Once the closing event's handlers have run: the last one of a click (Base UI's) puts the focus on the picked row.
    await Promise.resolve()
    field.focus({ preventScroll: true })
  }
  const pick = async (action: TextMenuAction, act: () => boolean | Promise<boolean>) => {
    await giveFocusBack()
    const done = document.activeElement === field && (await act())
    analytics.track({ event: 'text_menu_used', action, outcome: done ? 'done' : 'failed' })
  }
  return (
    <AnchoredMenu
      open={open}
      onClose={() => {
        setOpen(false)
        void giveFocusBack()
      }}
      point={target}
      over={field}
      className="text-menu"
      items={() => (field.closest('.xterm') ? terminalMenuItems : textMenuItems)(target, {
        replace: (word) => void pick('suggestion', () => replaceSelected(target.misspelled, word)),
        learn: () => void pick('learn', () => window.codync.textMenu.learn(target.misspelled)),
        edit: (command) => void pick(command, () => {
          window.codync.textMenu.edit(command)
          return true
        }),
      })}
    />
  )
}
