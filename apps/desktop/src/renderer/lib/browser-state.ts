import { fill } from '../../shared/fill.ts'
import type { BrowserControl, BrowserState, OpenBrowser } from '@shared/models'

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

/** What the view says of who has the browser of the bot `name`. */
export function browserControlNote(control: BrowserControl, name: string, tr: (text: string) => string): string {
  const note = {
    bot: '{name} is using it. Take over to click and type.',
    user: 'You have it. {name} waits until you hand it back.',
    elsewhere: '{name} is controlled elsewhere. Hand back there first or wait five minutes after leaving.',
  }[control]
  return fill(tr(note), { name })
}
