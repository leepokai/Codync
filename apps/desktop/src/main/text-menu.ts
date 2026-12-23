import { ipcMain, type WebContents } from 'electron'
import type { TextEdit, TextMenuTarget } from '../shared/ipc'

// A text field's right-click menu is Codync's own (`views/TextMenu.tsx`), but only the main process hears what the
// click found (the misspelled word, its suggestions, what can be cut or pasted) and can paste or add to the dictionary.

const edits: Record<TextEdit, (contents: WebContents) => void> = {
  cut: (contents) => contents.cut(),
  copy: (contents) => contents.copy(),
  paste: (contents) => contents.paste(),
  select_all: (contents) => contents.selectAll(),
}

/** Tells a window's page of each right-click in one of its own text fields: not in a page it embeds. */
export function offerTextMenu(contents: WebContents) {
  contents.on('context-menu', (_e, params) => {
    if (!params.isEditable || params.frame !== contents.mainFrame) return
    const { canCut, canCopy, canPaste, canSelectAll } = params.editFlags
    contents.send('textMenu:open', {
      x: params.x,
      y: params.y,
      misspelled: params.misspelledWord,
      suggestions: params.dictionarySuggestions,
      can: { cut: canCut, copy: canCopy, paste: canPaste, select_all: canSelectAll },
    } satisfies TextMenuTarget)
  })
}

export function registerTextMenu() {
  ipcMain.on('textMenu:edit', (e, command: TextEdit) => edits[command](e.sender))
  ipcMain.handle('textMenu:learn', (e, word: string) => e.sender.session.addWordToSpellCheckerDictionary(word))
}
