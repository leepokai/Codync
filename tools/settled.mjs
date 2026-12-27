// Answers that can lead back to each other, for `source-names.mjs` and `text-flow.mjs`: what `describe` says takes what
// `line` says, which takes what `describe` says.

/** What tells one thing an answer holds from another: a text by its place, a parameter by itself. */
const key = (one) => one.node ?? one.param ?? one

/** How often one answer is read again at most: more than any needs, so that a pair that never agrees can't run for ever. */
const LIMIT = 200

/**
 * Lists, each found once by its `work`. One asked for while it is read says what it holds so far, and when it turns out to
 * hold more, whoever took that is read again, until nothing changes. So no answer hangs on which was asked for first.
 */
export class Settled {
  constructor() {
    /** The one that is read now, those to read again, and those read since the first was asked for. */
    Object.assign(this, { reading: undefined, again: new Set(), open: [] })
  }

  /** The list kept in `one`, an object of the asker's: found by `work` the first time. */
  of(one, work) {
    if (one.whole) return one.found
    const { reading } = this
    if (!one.takers) {
      Object.assign(one, { found: [], takers: new Set(), work, times: 0 })
      this.open.push(one)
      this.read(one)
    }
    if (reading) one.takers.add(reading)
    else this.settle()
    return one.found
  }

  read(one) {
    const { reading } = this
    this.reading = one
    const now = one.work()
    this.reading = reading
    if (now.length === one.found.length && now.every((thing, i) => key(thing) === key(one.found[i]))) return
    one.found = now
    for (const taker of one.takers) this.again.add(taker)
  }

  settle() {
    for (const one of this.again) {
      this.again.delete(one)
      if (one.times++ < LIMIT) this.read(one)
    }
    for (const one of this.open) Object.assign(one, { whole: true, takers: undefined, work: undefined })
    this.open = []
  }
}
