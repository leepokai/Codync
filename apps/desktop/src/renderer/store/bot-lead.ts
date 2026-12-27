import type { Bot } from '@shared/models'
import type { HostClient } from '../client/host-client'

/** A host call that, when refused, runs `undo` before the error shows. */
type Perform = (op: (c: HostClient) => Promise<unknown>, undo: () => void) => unknown

/** One computer's lead role: a change shows its star at once, then is sent; a refusal takes it back. */
export class BotLead {
  private bots: () => Map<string, Bot>
  private changed: () => void
  private perform: Perform
  constructor(bots: () => Map<string, Bot>, changed: () => void, perform: Perform) {
    this.bots = bots
    this.changed = changed
    this.perform = perform
  }

  /** Makes `bot` the lead, in place of the one before. */
  give(bot: Bot) {
    this.change('setLead', bot, bot.id)
  }

  /** Takes the role from `bot`, leaving the computer without a lead. A lead another app picked meanwhile keeps its star, as on the host. */
  take(bot: Bot) {
    const lead = this.current()
    this.change('removeLead', bot, lead === bot.id ? undefined : lead)
  }

  private change(method: 'setLead' | 'removeLead', bot: Bot, lead: string | undefined) {
    const before = this.current()
    this.show(lead)
    this.perform((c) => c.call(method, { botId: bot.id }), () => {
      // Another app's pick that came in since stays.
      if (this.current() === lead) this.show(before)
    })
  }

  private current() {
    return [...this.bots().values()].find((b) => b.lead)?.id
  }

  private show(lead: string | undefined) {
    const bots = this.bots()
    for (const [id, b] of bots) bots.set(id, { ...b, lead: id === lead })
    this.changed()
  }
}
