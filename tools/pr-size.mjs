// How large a pull request may be (docs/guides/after-code-change/splitting.md): repo-lint's `pr-size` and the note a
// commit prints while a branch grows. The counting itself is tools/after-code-change/plan.mjs's sizeOf(), so the plan of
// after-code-change says the same before anything is walked.
import { SIZE_LIMIT, sizeOf } from './after-code-change/plan.mjs'
import { waiver } from './pr-prove.mjs'
import { saysWhy } from './user-docs.mjs'

export const GUIDE = 'docs/guides/after-code-change/splitting.md'
// Pull requests that only carry what others reviewed: a release branch, `main` merged back into `dev`, Dependabot's.
const CARRIES = /^(dependabot|release)\/|back-merge/
// From this many lines on, a commit says how much room is left: early enough to cut the rest into a part of its own.
export const NOTE_FROM = SIZE_LIMIT * 2 / 3

/** repo-lint's `pr-size`: a pull request with more code than one review can hold, unless its description's
 * `Size: N/A: <why>` line says why it can't be split. */
export const prSize = (src) => {
  if (!src.base || CARRIES.test(src.branch ?? '') || saysWhy(waiver(src.description, 'Size') ?? '')) return []
  const { lines, over, largest } = sizeOf(src.base.lines())
  if (!over) return []
  return [
    `${lines} changed lines of code (limit ${SIZE_LIMIT}), the most in ${largest.join(', ')}`,
    ...(src.description === undefined ? [] : ['and the description has no line "Size: N/A: <why>" with a reason on it (N/A, one word or the <why> as it stands is none)']),
  ]
}

/** What a commit prints on a branch that nears the limit, else nothing. */
export const sizeNote = (files) => {
  const { lines } = sizeOf(files)
  if (lines < NOTE_FROM) return undefined
  return `pr-size: this branch changes ${lines} lines of code; a pull request holds ${SIZE_LIMIT}. ${lines > SIZE_LIMIT ? 'Split it before you go on' : 'Finish this part and put the rest in the next one'} (${GUIDE}).`
}
