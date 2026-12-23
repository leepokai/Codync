import { rebase, same } from './draft-rebase.ts'
import type { BotDraft } from './models'

/**
 * The draft of a settings form that saves as you edit, with what it is weighed against: the bot as the form last saw it
 * on the host (`known`) and the draft its save on the way carries (`sent`). Without `sent`, the echo of the form's own
 * save reads as a change made elsewhere and takes back an edit undone meanwhile. Saves go one at a time: `send`, then `landed`.
 */
export class AutosavedDraft {
  draft: BotDraft
  private known: BotDraft
  private sent: BotDraft | null = null

  private readonly onUndo?: () => void

  constructor(bot: BotDraft, onUndo?: () => void) {
    this.onUndo = onUndo
    this.draft = bot
    this.known = bot
  }

  /** The host has `fresh` now: each field not edited here takes it. */
  follow(fresh: BotDraft) {
    const followed = rebase(this.draft, this.known, fresh, this.sent ?? this.known)
    if (this.sent && !same(followed, rebase(this.draft, this.known, fresh))) this.onUndo?.()
    this.draft = followed
    this.known = fresh
  }

  /** The draft to save over `saved`, the bot the host has now, or null when it has every edit already. */
  send(saved: BotDraft): BotDraft | null {
    this.follow(saved)
    if (same(this.draft, saved)) return null
    this.sent = this.draft
    return this.draft
  }

  /** The save on the way ended: the host answered with `saved`, or refused it (null). */
  landed(saved: BotDraft | null) {
    if (saved) this.follow(saved)
    this.sent = null
  }
}
