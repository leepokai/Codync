import type { TextEdit, TextMenuTarget } from '../../shared/ipc.ts'
import type { MenuItem } from '../components/Menu'

export interface TextMenuActions {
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
  const edit = (command: TextEdit, title: string, icon: string) => ({ title, icon, disabled: !can[command], action: () => act.edit(command) })
  return [
    ...spelling,
    { ...edit('cut', 'Cut', 'scissors'), divider: spelling.length > 0 },
    edit('copy', 'Copy', 'square.on.square'),
    edit('paste', 'Paste', 'doc.on.clipboard'),
    edit('select_all', 'Select all', 'cursorarrow'),
  ]
}
