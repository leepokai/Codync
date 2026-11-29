import type { CloudAssistant } from '@shared/network'

/** `chatgpt@cloud`: how bots and sessions write to it. */
export const assistantAddress = (a: CloudAssistant) => `${a.address}@cloud`

/** Under its name: its address, the domain it comes from (its label is its own claim, the domain isn't) and, while
 * letters wait for it on this computer, `waiting` (how many, never their text). */
export const assistantDetail = (a: CloudAssistant, waiting = '') =>
  [assistantAddress(a), a.domain, a.unread ? waiting : ''].filter(Boolean).join(' · ')

/** The longest name an address holds, as the cloud keeps it. */
export const limitAssistantName = (typed: string) => typed.slice(0, 40)
