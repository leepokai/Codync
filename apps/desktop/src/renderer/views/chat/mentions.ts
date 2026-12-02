// The composer's `@` list in a group: who it offers, and what picking one writes. The rules for who
// a message reaches are the host's: docs/features/groups-and-replies.md.
import type { Bot } from '../../../shared/models.ts'

/**
 * The `@partial` being typed at the end of the draft, lowercased, if any. A member's full name and
 * its space end it, so the next Return sends instead of offering a longer name that holds this one.
 */
function mentionQuery(draft: string, members: Bot[]): string | null {
  const at = draft.lastIndexOf('@')
  if (at < 0 || (at > 0 && !/\s/.test(draft[at - 1]!))) return null
  const query = draft.slice(at + 1).toLowerCase()
  if (/^\s|\n/.test(query) || query.length > 24) return null
  return members.some((m) => query === `${m.name.toLowerCase()} `) ? null : query
}

/** The group's `members` whose name holds the `@partial` at the end of the draft. */
export function mentionSuggestions(draft: string, members: Bot[]): Bot[] {
  const query = mentionQuery(draft, members)
  return query === null ? [] : members.filter((m) => m.name.toLowerCase().includes(query))
}

/** The draft with the `@partial` at its end replaced by `member`'s name, ready for the message. */
export function withMention(draft: string, member: Bot): string {
  return `${draft.slice(0, draft.lastIndexOf('@'))}@${member.name} `
}

/** Ways to `@`-mention `member` on the host (`host/src/chat/group.rs`): full name, spaceless, or first word. */
function memberHandles(member: Bot): string[] {
  const lower = member.name.trim().toLowerCase()
  if (!lower) return []
  const words = lower.split(/\s+/)
  return [...new Set([lower, words.join(''), words[0]!])]
}

interface LeadingMention {
  handle: string
  member: Bot | null
  exact: boolean
  matchedLength: number
}

function matchHandlePrefix(afterAt: string, handle: string): number | null {
  const maxLen = Math.min(afterAt.length, handle.length + 4)
  for (let L = 1; L <= maxLen; L++) {
    const candidate = afterAt.slice(0, L)
    const lower = candidate.toLowerCase()
    if (lower === handle) {
      const rest = afterAt.slice(L)
      if (rest !== '' && /^[a-z0-9_]/i.test(rest)) return null
      return L
    }
    if (lower.length > handle.length) {
      break
    }
  }
  return null
}

/** The leading explicit `@handle` (or `@all`/`@everyone`) in a draft, matching the host's boundary rules. */
function leadingMention(draft: string, members: Bot[]): LeadingMention | null {
  if (!draft.startsWith('@')) return null
  const afterAt = draft.slice(1)
  let leading: LeadingMention | null = null
  for (const member of members) {
    const full = member.name.trim().toLowerCase()
    for (const handle of memberHandles(member)) {
      const matchedChars = matchHandlePrefix(afterAt, handle)
      if (matchedChars === null) continue
      const exact = handle === full
      if (!leading || handle.length > leading.handle.length || (handle.length === leading.handle.length && exact && !leading.exact)) {
        leading = { handle, member, exact, matchedLength: 1 + matchedChars }
      }
    }
  }
  const all = /^@(all|everyone)(?![a-z0-9_])/i.exec(draft)
  if (all && (!leading || all[1]!.length > leading.handle.length)) {
    return { handle: all[1]!.toLowerCase(), member: null, exact: false, matchedLength: all[0].length }
  }
  return leading
}

/**
 * Puts `member` at the front of `draft` as the group's explicit recipient. A trailing `@partial` is completed first
 * by [`withMention`] when it matches at least one member (the `@` menu is open); an existing leading mention,
 * including `@all` or a host alias, is replaced so repeated presses stay idempotent.
 */
export function withMentionChip(draft: string, members: Bot[], member: Bot): string {
  if (mentionSuggestions(draft, members).length > 0) return withMention(draft, member)
  const leading = leadingMention(draft, members)
  if (leading && leading.member?.id === member.id && leading.handle === member.name.trim().toLowerCase()) return draft
  if (leading === null) return `@${member.name} ${draft}`
  const rest = draft.slice(leading.matchedLength)
  if (!rest) return `@${member.name} `
  if (/^[ \t]/.test(rest)) return `@${member.name} ${rest.replace(/^[ \t]+/, '')}`
  return `@${member.name}${rest}`
}

/** The member named at the front of `draft`, for the chip's active state. */
export function selectedMention(draft: string, members: Bot[]): Bot | null {
  return leadingMention(draft, members)?.member ?? null
}

/**
 * What Return does with a member highlighted: pick it, except on a whole `@all` or `@everyone`,
 * which the list doesn't offer and which sends to the room.
 */
export function returnMentions(_picked: Bot, draft: string): boolean {
  return !/(^|\s)@(all|everyone)\s*$/i.test(draft)
}
