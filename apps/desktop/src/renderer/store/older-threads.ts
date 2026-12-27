import { normalizeWork, type WorkTask } from '@shared/work'

/** An ended thread of a bot's from before the last day, which its `work` no longer carries (`olderThreads`). */
export type OlderThread = WorkTask & { botId: string }

/** One page of `olderThreads`: ended threads of every bot on the computer, newest first. */
export function parseOlderThreads(raw: unknown): { threads: OlderThread[]; more: boolean } {
  const page = raw as { threads?: unknown; more?: unknown } | null
  const threads = Array.isArray(page?.threads) ? (page.threads as { botId?: unknown }[]) : []
  return {
    threads: threads.flatMap((t) => (typeof t?.botId === 'string' ? normalizeWork([t]).map((task) => ({ ...task, botId: t.botId as string })) : [])),
    more: page?.more === true,
  }
}

/** `roster` with each bot's older threads after its own `work`; a task its `work` has keeps that row. */
export function withOlderThreads<T extends { bot: { id: string; work: WorkTask[] } }>(roster: T[], olderOf: (of: T) => OlderThread[]): T[] {
  return roster.map((of) => {
    const older = olderOf(of).filter((t) => t.botId === of.bot.id && !of.bot.work.some((w) => w.id === t.id))
    return older.length ? { ...of, bot: { ...of.bot, work: [...of.bot.work, ...older] } } : of
  })
}

/** What "Delete old threads" offers: never, a week, a month, three months. */
const KEEP_CHOICES = [0, 7, 30, 90]

/** The choices in order, with the computer's own number where another device set one the menu lacks. */
export function keepChoices(current: number): number[] {
  return [...new Set([...KEEP_CHOICES, current])].sort((a, b) => a - b)
}

const key = (t: { botId: string; id: string }) => `${t.botId}/${t.id}`

/** A computer's older threads, a page at a time: the first once the Threads list shows, the next as it scrolls to its end. */
export class OlderThreads {
  /** The pages the host sent; the next asks before the oldest of them. */
  rows: OlderThread[] = []
  /** Ended threads that left their bot's `work` (past its last day) while connected, as they last read. */
  private kept = new Map<string, OlderThread>()
  /** Threads dropped here: their bot's next `work` without them doesn't keep them. */
  private dropped = new Set<string>()
  /** The host has more before the oldest row. */
  more = true
  /** A page was asked for since the last `reset`. */
  started = false
  /** Listed as last read (the mirror's copy, or before a reconnect): still shown, so the Threads list keeps its order,
   *  until the first page asked again replaces them. */
  stale = false
  private loading = false
  private epoch = 0
  /** Threads opened by id (`find`): held through a reconnect, which lists only the first page again, until the computer
   *  deletes old threads. */
  private readonly opened = new Map<string, OlderThread>()

  private readonly changed: () => void

  constructor(changed: () => void) {
    this.changed = changed
  }

  /** A new hello (a reconnect), another keep choice: what was listed may be stale. It stays listed until the first page
   *  replaces it, so the list doesn't shrink and grow back; the rows kept from `work` so far join it, one kept from here on
   *  stays over that page. `deleted`: the computer deleted some, so none is held for having been opened. */
  reset(deleted = false) {
    if (deleted) this.opened.clear()
    this.restart(this.shown, true)
  }

  /** Another computer's database: its rows go at once. */
  forget() {
    this.dropped.clear()
    this.opened.clear()
    this.restart([], false)
  }

  /** The rows the mirror kept (`shown`), listed until the first page replaces them. */
  restore(rows: OlderThread[]) {
    this.dropped.clear()
    this.restart(rows, true)
  }

  /** Starts the paging over from `rows`; the threads dropped here stay dropped, so a page asked before the drop reached
   *  the computer doesn't bring one back. */
  private restart(rows: OlderThread[], stale: boolean) {
    this.epoch++
    this.rows = rows
    this.kept.clear()
    this.more = true
    this.started = false
    this.loading = false
    this.stale = stale
  }

  /** Every older thread to list: the ones kept from `work` over their paged rows, which may be stale. */
  get shown(): OlderThread[] {
    return [...this.kept.values(), ...this.rows.filter((t) => !this.kept.has(key(t)))]
  }

  /** The thread `taskId`, listed or once opened. */
  held(taskId: string): OlderThread | undefined {
    for (const t of this.kept.values()) if (t.id === taskId) return t
    return this.rows.find((t) => t.id === taskId) ?? this.opened.get(taskId)
  }

  /** A bot's `work` changed from `was` to `now`: an ended thread it no longer carries stays listed, as it last read. */
  keep(botId: string, was: WorkTask[] | undefined, now: WorkTask[]) {
    const left = (was ?? []).filter((t) => t.endedAt !== null && !now.some((w) => w.id === t.id) && !this.dropped.has(key({ botId, id: t.id })))
    for (const t of left) this.kept.set(key({ botId, id: t.id }), { ...t, botId })
    if (left.length) this.changed()
  }

  /** Takes a task out (dropped); the returned function puts it back. */
  drop(botId: string, taskId: string): () => void {
    const [rows, kept, opened] = [this.rows, new Map(this.kept), this.opened.get(taskId)]
    this.rows = rows.filter((t) => t.botId !== botId || t.id !== taskId)
    const was = this.kept.delete(key({ botId, id: taskId }))
    this.opened.delete(taskId)
    this.dropped.add(key({ botId, id: taskId }))
    if (this.rows.length !== rows.length || was) this.changed()
    return () => {
      this.rows = rows
      this.kept = kept
      if (opened) this.opened.set(taskId, opened)
      this.dropped.delete(key({ botId, id: taskId }))
      this.changed()
    }
  }

  /** Finds a bot's thread `taskId`, held or page by page through `ask` (the bot's `olderThreads`), and lists it: a chat's
   *  row may open one the list hasn't paged to. False once it is gone. Asked from the start again when the list starts
   *  over meanwhile (the computer deleted old threads): a page from before may hold a thread that went. */
  async find(taskId: string, ask: (before: number | undefined) => Promise<unknown>): Promise<boolean> {
    const held = this.held(taskId)
    if (held) {
      this.opened.set(taskId, held)
      return true
    }
    const epoch = this.epoch
    let before: number | undefined
    for (;;) {
      const page = parseOlderThreads(await ask(before))
      if (epoch !== this.epoch) return this.find(taskId, ask)
      const found = page.threads.find((t) => t.id === taskId)
      if (found) {
        this.kept.set(key(found), found)
        this.opened.set(taskId, found)
        this.changed()
        return true
      }
      const next = Math.min(...page.threads.flatMap((t) => (t.endedAt === null ? [] : [t.endedAt])))
      if (!page.more || !Number.isFinite(next) || next === before) return false
      before = next
    }
  }

  /** A task renamed (`renameWork`): an older thread left its bot's `work`, so no sync brings its new name. It reads as
   *  the computer saved it, on one line with single spaces. */
  retitle(botId: string, taskId: string, title: string) {
    const saved = title.split(/\s+/).filter(Boolean).join(' ')
    const named = (t: OlderThread) => (t.botId === botId && t.id === taskId ? { ...t, title: saved } : t)
    const opened = this.opened.get(taskId)
    if (opened) this.opened.set(taskId, named(opened))
    const was = this.kept.get(key({ botId, id: taskId }))
    if (was) this.kept.set(key({ botId, id: taskId }), named(was))
    const rows = this.rows.map(named)
    if (!was && !opened && rows.every((t, i) => t === this.rows[i])) return
    this.rows = rows
    this.changed()
  }

  /** The next page, asked with `before` the oldest row's `endedAt` (none for the first, stale rows counting for none);
   *  the first after a `reset` replaces the stale rows. */
  async loadNext(ask: (before: number | undefined) => Promise<unknown>) {
    if (this.loading || !this.more) return
    this.loading = true
    this.started = true
    const epoch = this.epoch
    const ended = this.stale ? [] : this.rows.flatMap((t) => (t.endedAt === null ? [] : [t.endedAt]))
    try {
      const page = parseOlderThreads(await ask(ended.length ? Math.min(...ended) : undefined))
      if (epoch !== this.epoch) return
      if (this.stale) {
        this.stale = false
        this.rows = []
      }
      const have = new Set(this.rows.map(key))
      const added = page.threads.filter((t) => !have.has(key(t)) && !this.dropped.has(key(t)))
      this.rows = [...this.rows, ...added]
      // A page that adds nothing would ask for itself again: stop there.
      this.more = page.more && added.length > 0
      this.changed()
    } catch (e) {
      // ponytail: a failed page stops paging until the next reset (a reconnect), so a list end in view can't loop on it.
      if (epoch === this.epoch) this.more = false
      throw e
    } finally {
      if (epoch === this.epoch) this.loading = false
    }
  }
}
