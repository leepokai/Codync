import type { BrowserState } from '@shared/models'

/** What a bot's *Browser* switch gives, or why it can't be turned on, translated. */
export function browserNote(browser: BrowserState, tr: (text: string) => string): string {
  if (!browser.supported) return tr("There's no browser for this kind of computer.")
  const gives = tr('A browser of its own for this bot, with its own sign-ins. Yours is never touched.')
  return browser.setup.state === 'missing' ? `${gives} ${tr('The first time, this computer downloads it (about 230 MB).')}` : gives
}
