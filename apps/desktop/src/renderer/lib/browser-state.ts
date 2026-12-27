import type { BrowserState, OpenBrowser } from '@shared/models'

/** What a bot's *Browser* switch gives, or why it can't be turned on, translated. */
export function browserNote(browser: BrowserState, tr: (text: string) => string): string {
  if (!browser.supported) return tr("There's no browser for this kind of computer.")
  const gives = tr('A browser of its own for this bot, with its own sign-ins. Yours is never touched.')
  return browser.setup.state === 'missing' ? `${gives} ${tr('The first time, this computer downloads it (about 230 MB).')}` : gives
}

/** What the capsule over the message box says of an open browser. */
export function openBrowserLabel(open: OpenBrowser, tr: (text: string) => string): { text: string; needsYou: boolean } {
  const site = open.site ?? tr('Blank page')
  if (open.control === 'user') return { text: `${site} · ${tr('You have it')}`, needsYou: false }
  return open.asks ? { text: `${site} · ${tr('Needs you')}`, needsYou: true } : { text: site, needsYou: false }
}
