#!/usr/bin/env node
// Checks a commit message against AGENTS.md's commit rules (Conventional Commits); `.githooks/commit-msg` runs it.
// Usage: node tools/commit-msg.mjs <message file>
//        PR_TITLE=<title> PR_BASE=<branch> node tools/commit-msg.mjs --title
// The second checks a pull request's title (tools/pr-validation.py and tools/pr-gate.py run it): one problem a line.
import { readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

// `merge` is for a merge commit's own subject (`merge: bring dev into feat/x`).
const TYPES = ['feat', 'fix', 'refactor', 'perf', 'docs', 'test', 'build', 'ci', 'chore', 'merge']
const MAX_SUBJECT = 72
// Messages git writes itself.
const GENERATED = /^(Merge |Revert "|Reapply "|fixup! |squash! |amend! )/
const HEADER = new RegExp(`^(${TYPES.join('|')})(\\([a-z0-9][a-z0-9,/._ -]*\\))?!?: \\S`)
const CJK = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u

/** What is wrong with `message`, one line each; empty when it follows the rules. */
export const problems = (message) => lineProblems(message.split('\n').filter((line) => !line.startsWith('#')))

// The rules on a message's lines once git's `#` comments are gone.
const lineProblems = (lines) => {
  const subject = lines[0] ?? ''
  if (!subject.trim() || GENERATED.test(subject)) return []
  const found = []
  if (!HEADER.test(subject)) found.push(`Start the subject with \`type(scope): \` or \`type: \`, type one of ${TYPES.join(', ')}, scope lowercase (\`fix(desktop): …\`).`)
  if (subject.length > MAX_SUBJECT) found.push(`Shorten the subject to ${MAX_SUBJECT} characters at most (it has ${subject.length}; aim for 50): put the detail in the body.`)
  if (/\.\s*$/.test(subject)) found.push('End the subject without a period.')
  if (CJK.test(subject)) found.push('Write the subject in English.')
  if (lines.length > 1 && lines[1].trim()) found.push('Leave a blank line between the subject and the body.')
  return found
}

/**
 * What is wrong with a pull request's title. A release into main is titled its own way (`release: 2.61.2`). Of the
 * subjects git writes itself only a revert's passes: `Merge the fix…` would otherwise skip the Prove check.
 */
export const titleProblems = (title, base) => {
  if (base === 'main' || /^(Revert|Reapply) "/.test(title)) return []
  if (!title.trim() || GENERATED.test(title)) return [`Title it \`type(scope): subject\`, type one of ${TYPES.join(', ')}.`]
  return lineProblems([title]) // no comment stripping: `#123 fix the queue` is a title, not a comment
}

const main = () => {
  if (process.argv[2] === '--title') {
    const found = titleProblems(process.env.PR_TITLE ?? '', process.env.PR_BASE)
    process.stdout.write(found.map((p) => `${p}\n`).join(''))
    process.exitCode = found.length ? 1 : 0
    return
  }
  const found = problems(readFileSync(process.argv[2], 'utf8'))
  if (!found.length) return
  process.stderr.write(`Commit message (AGENTS.md#issues-commits-and-pull-requests):\n${found.map((p) => `  - ${p}`).join('\n')}\n`)
  process.exit(1)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
