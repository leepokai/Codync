import { joinDictated } from './dictation-pieces.ts'

/** How many of the first characters `a` and `b` have in common. */
function shared(a: string[], b: string[]) {
  const differs = a.findIndex((c, i) => c !== b[i])
  return differs < 0 ? a.length : differs
}

/** How many characters of `a` still open or close `b`. */
function kept(a: string[], b: string[]) {
  const start = shared(a, b)
  return start + shared(a.slice(start).reverse(), b.slice(start).reverse())
}

/** `list` with `typed` in place of what stands from `start` to `end`, which may lie outside it. */
function replaced(list: string[], start: number, end: number, typed: string[]) {
  const within = (at: number) => Math.min(Math.max(at, 0), list.length)
  return [...list.slice(0, within(start)), ...typed, ...list.slice(within(end))]
}

/**
 * The message box while on-device speech writes into it (the phones' `DictatedText`): the user's own text, and between it
 * the words heard so far. Each time the words change they take the earlier ones' place, and what the user typed meanwhile
 * stays; without the words, the box is only what the user wrote.
 */
export class DictatedText {
  /** The user's text before the words, by character: the draft dictation started after. */
  private head: string[]
  /** The words, with the space before them. */
  private words: string[] = []
  /** What the user typed after the words. */
  private tail: string[] = []

  constructor(draft: string) {
    this.head = [...draft]
  }

  /** The box with `words` in place of the ones heard before. */
  heard(words: string, box: string): string {
    const now = this.typed(box)
    const joined = joinDictated(now.head.join(''), words)
    // A blank draft goes as its first words come.
    this.head = joined.startsWith(now.head.join('')) ? now.head : []
    this.words = [...joined].slice(this.head.length)
    this.tail = now.tail
    return joined + this.tail.join('')
  }

  /** The box without the words: the draft from before, and what the user typed meanwhile. */
  discarded(box: string): string {
    const now = this.typed(box)
    const head = now.head.join('')
    const tail = now.tail.join('')
    return /^\s/.test(tail) && /\S$/.test(head) ? head + tail : joinDictated(head, tail.trimStart())
  }

  /**
   * The user's text with what they changed since the words last did: all around the words while those stand whole in the
   * box, else one stretch of it, replaced by another. Typed into the words, it goes after them, where the next words don't
   * write over it.
   */
  private typed(box: string): { head: string[]; tail: string[] } {
    const { head, words, tail } = this
    const old = [...head, ...words, ...tail]
    const now = [...box]
    const at = this.wordsAt(now)
    if (at !== null) return { head: now.slice(0, at), tail: now.slice(at + words.length) }
    const start = shared(old, now)
    if (start === old.length && start === now.length) return { head, tail }
    const same = shared(old.slice(start).reverse(), now.slice(start).reverse())
    const end = old.length - same
    const typed = now.slice(start, now.length - same)
    const afterWords = head.length + words.length
    const isDraft = start < head.length || end <= head.length
    return {
      head: replaced(head, start, end, isDraft ? typed : []),
      tail: replaced(tail, start - afterWords, end - afterWords, isDraft ? [] : typed),
    }
  }

  /**
   * Where the words stand whole in the box `now`, or null. The user's own text may hold the same words: theirs is the place
   * with the most of it around, and at least half, or the box holds another text.
   */
  private wordsAt(now: string[]): number | null {
    const { head, words, tail } = this
    if (words.length === 0) return null
    let place = { at: -1, own: -1 }
    for (let at = 0; at + words.length <= now.length; at++) {
      if (!words.every((c, i) => c === now[at + i])) continue
      const own = kept(head, now.slice(0, at)) + kept(tail, now.slice(at + words.length))
      if (own > place.own) place = { at, own }
    }
    return place.at >= 0 && place.own * 2 >= head.length + tail.length ? place.at : null
  }
}
