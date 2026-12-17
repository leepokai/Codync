// The people a commit credits as co-authors (docs/guides/issue-pr-review.md#our-own-version): only a
// `Co-authored-by` line with GitHub's numeric noreply address counts, and only its numeric user id is trusted, never
// the name or login written beside it. Shared with tools/contributor-invite.mjs.

const TRAILER = /^Co-authored-by:[^<\n]*<([1-9]\d{0,11})\+[A-Za-z0-9-]{1,39}@users\.noreply\.github\.com>[ \t]*$/gim;

/** The GitHub user ids credited in the commit messages, each once, in order of appearance. */
export function coAuthorIds(messages: string): string[] {
  return [...new Set(Array.from(messages.matchAll(TRAILER), (m) => m[1]))];
}
