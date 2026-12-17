// The composer's `@` list in a group: who it offers, and what picking one writes. The rules for who
// a message reaches are the host's: docs/features/groups-and-replies.md.
import type { Bot } from '../../../shared/models.ts'

/**
 * The `@partial` being typed at the end of the draft, lowercased, if any. A member's full name and
 * its space end it, so the next Return sends instead of offering a longer name that holds this one.
 */
/** A remote member's id is its `handle@computer` address. Picking it inserts that, not the shared display name. */
export function mentionToken(member: Bot): string {
  return member.id.includes('@') ? member.id : member.name
}

/** The computer a remote member runs on, so two bots with the same name can be told apart. */
export function mentionDetail(member: Bot): string {
  return member.id.includes('@') && member.cwd ? member.cwd : member.description
}

function mentionQuery(draft: string, members: Bot[]): string | null {
  const at = draft.lastIndexOf('@')
  if (at < 0 || (at > 0 && !/\s/.test(draft[at - 1]!))) return null
  const query = draft.slice(at + 1).toLowerCase()
  if (/^\s|\n/.test(query) || query.length > 24) return null
  const done = (m: Bot) => query === `${m.name.toLowerCase()} ` || query === `${mentionToken(m).toLowerCase()} `
  return members.some(done) ? null : query
}

/** The group's `members` whose name, address or computer holds the `@partial` at the end of the draft. */
export function mentionSuggestions(draft: string, members: Bot[]): Bot[] {
  const query = mentionQuery(draft, members)
  if (query === null) return []
  return members.filter((m) => {
    if (m.name.toLowerCase().includes(query)) return true
    if (!m.id.includes('@')) return false
    return mentionToken(m).toLowerCase().includes(query) || m.cwd.toLowerCase().includes(query)
  })
}

/** The draft with the `@partial` at its end replaced by `member`'s name, or a remote member's address. */
export function withMention(draft: string, member: Bot): string {
  return `${draft.slice(0, draft.lastIndexOf('@'))}@${mentionToken(member)} `
}

/**
 * What Return does with a member highlighted: pick it, except on a whole `@all` or `@everyone`,
 * which the list doesn't offer and which sends to the room.
 */
export function returnMentions(_picked: Bot, draft: string): boolean {
  return !/(^|\s)@(all|everyone)\s*$/i.test(draft)
}
