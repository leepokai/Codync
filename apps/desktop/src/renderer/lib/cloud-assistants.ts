import type { CloudAssistant } from '@shared/network'

/** `chatgpt@cloud`: how bots and sessions will write to it. */
export const assistantAddress = (a: CloudAssistant) => `${a.address}@cloud`

/** Under its name: its address and the domain it comes from (its label is its own claim, the domain isn't). */
export const assistantDetail = (a: CloudAssistant) => [assistantAddress(a), a.domain].filter(Boolean).join(' · ')

/** The longest name an address holds, as the cloud keeps it. */
export const limitAssistantName = (typed: string) => typed.slice(0, 40)
