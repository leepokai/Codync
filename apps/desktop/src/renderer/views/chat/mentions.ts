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

/** The leading explicit `@name ` (or `@all`/`@everyone`) in a draft, if any. */
function leadingMention(draft: string, members: Bot[]): string | null {
  const lowered = draft.toLowerCase()
  let leading: string | null = null
  for (const member of members) {
    const name = member.name.toLowerCase()
    const rest = lowered.slice(name.length + 1)
    if (lowered.startsWith(`@${name}`) && (rest === '' || /^[ \t]/.test(rest)) && name.length > (leading?.length ?? -1)) leading = name
  }
  const all = /^@(all|everyone)(?:[ \t]|$)/.exec(lowered)
  return leading ?? (all ? all[1]! : null)
}

/**
 * Puts `member` at the front of `draft` as the group's explicit recipient. A trailing `@partial` is completed first
 * by [`withMention`] (the chip is pressed while the `@` menu is open); an existing leading mention, including
 * `@all`, is replaced so repeated presses stay idempotent.
 */
export function withMentionChip(draft: string, members: Bot[], member: Bot): string {
  const query = mentionQuery(draft, members)
  if (query !== null && (!/\s/.test(query) || members.some((m) => m.name.toLowerCase().includes(query)))) return withMention(draft, member)
  const leading = leadingMention(draft, members)
  if (leading === member.name.toLowerCase()) return draft
  const rest = leading === null ? draft : draft.slice(leading.length + 1).replace(/^[ \t]+/, '')
  return `@${member.name} ${rest}`
}

/** The member named at the front of `draft`, for the chip's active state. */
export function selectedMention(draft: string, members: Bot[]): Bot | null {
  const leading = leadingMention(draft, members)
  return leading === null ? null : members.find((m) => m.name.toLowerCase() === leading) ?? null
}

/**
 * What Return does with a member highlighted: pick it, except on a whole `@all` or `@everyone`,
 * which the list doesn't offer and which sends to the room.
 */
export function returnMentions(_picked: Bot, draft: string): boolean {
  return !/(^|\s)@(all|everyone)\s*$/i.test(draft)
}
