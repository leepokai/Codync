import type { TextEdit, TextMenuTarget } from '../../shared/ipc.ts'
import type { MenuItem } from '../components/Menu'

interface TextMenuActions {
  /** Puts this suggestion in the misspelled word's place. */
  replace: (word: string) => void
  /** Adds the misspelled word to the spelling dictionary. */
  learn: () => void
  edit: (command: TextEdit) => void
}

/** Room for an icon, left empty, so a row without one lines up with the rows that have one. */
const noIcon: MenuItem['leading'] = []

/**
 * A text field's right-click menu, as the phones' system one: on a misspelled word its suggestions and Add to
 * dictionary, then the editing commands, dimmed when there is nothing for them to act on.
 */
export function textMenuItems({ misspelled, suggestions, can }: TextMenuTarget, act: TextMenuActions): MenuItem[] {
  const spelling: MenuItem[] = !misspelled ? [] : [
    ...(suggestions.length > 0
      ? suggestions.map((word) => ({ title: word, verbatim: true, leading: noIcon, action: () => act.replace(word) }))
      : [{ title: 'No spelling suggestions', leading: noIcon, disabled: true, action: () => {} }]),
    { title: 'Add to dictionary', icon: 'character.book.closed', action: act.learn },
  ]
  const edit = editItems(can, act)
  return [...spelling, { ...edit.cut, divider: spelling.length > 0 }, edit.copy, edit.paste, edit.select_all]
}

/** A terminal's: its field holds what is selected in the terminal, so there is only that to copy and nothing to cut. */
export function terminalMenuItems({ can }: TextMenuTarget, act: TextMenuActions): MenuItem[] {
  const edit = editItems(can, act)
  return [edit.copy, edit.paste]
}

function editItems(can: TextMenuTarget['can'], act: TextMenuActions): Record<TextEdit, MenuItem> {
  const item = (command: TextEdit, title: string, icon: string): MenuItem => ({ title, icon, disabled: !can[command], action: () => act.edit(command) })
  return {
    cut: item('cut', 'Cut', 'scissors'),
    copy: item('copy', 'Copy', 'square.on.square'),
    paste: item('paste', 'Paste', 'doc.on.clipboard'),
    select_all: item('select_all', 'Select all', 'cursorarrow'),
  }
}
