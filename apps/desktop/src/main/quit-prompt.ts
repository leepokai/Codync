import { app, dialog } from 'electron'
import { activate } from './headless'

/**
 * Quit's prompt: what stops with Codync, in plain words, and that closing the window keeps it running. A system
 * alert, since Quit is picked from the menu bar or tray, often with no Codync window open.
 */
export async function confirmQuit(tr: (text: string) => string): Promise<boolean> {
  const name = app.getName()
  activate()
  const { response } = await dialog.showMessageBox({
    type: 'question',
    message: tr('Quit {name}?').replaceAll('{name}', name),
    detail: tr('Your bots stop, routines don’t run, and your phone can’t reach this computer until you open {name} again. To keep them going, close the window instead.').replaceAll('{name}', name),
    buttons: [tr('Quit'), tr('Cancel')],
    defaultId: 0,
    cancelId: 1,
  })
  return response === 0
}
