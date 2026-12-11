#!/usr/bin/env node
// Checks a commit message against AGENTS.md's commit rules (Conventional Commits); `.githooks/commit-msg` runs it.
// Usage: node tools/commit-msg.mjs <message file>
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
export const problems = (message) => {
  const lines = message.split('\n').filter((line) => !line.startsWith('#'))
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

const main = () => {
  const found = problems(readFileSync(process.argv[2], 'utf8'))
  if (!found.length) return
  process.stderr.write(`Commit message (AGENTS.md#issues-commits-and-pull-requests):\n${found.map((p) => `  - ${p}`).join('\n')}\n`)
  process.exit(1)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
