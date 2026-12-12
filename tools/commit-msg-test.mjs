// Self-check for the commit message check: node tools/commit-msg-test.mjs
import { problems, titleProblems } from './commit-msg.mjs'

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

for (const good of [
  'fix(desktop): keep the composer open after a send',
  'feat(ios,android): add the usage card\n\nWhy it matters.\n',
  'build: bump version to 2.60.1',
  'refactor(host)!: rename the bot status enum',
  'fix(chat): Copy in the right-click menu copies the selection',
  "Merge branch 'fix/x' into dev",
  'Revert "fix(host): something"',
  'Reapply "fix(host): something"',
  'merge: bring dev into feat/x',
  'fixup! fix(host): something',
  '# only a comment\n',
  'docs: say why\n# Please enter the commit message\n',
]) check(problems(good).length === 0, `accepts: ${good} → ${problems(good)}`)

for (const bad of [
  'Fixed the composer',
  'style(host): format',
  'fix(Desktop): x',
  'fix: keep the composer open.',
  `fix(host): ${'a'.repeat(70)}`,
  'fix(host): 修正 composer',
  'fix(host): x\nbody right under the subject',
  'fix:no space',
]) check(problems(bad).length > 0, `rejects: ${bad}`)

for (const [title, base] of [
  ['fix(host): keep the queue', 'dev'],
  ['Revert "fix(host): keep the queue"', 'dev'],
  ['release: 2.61.2', 'main'],
  ['Release 2.52.0', 'main'],
]) check(titleProblems(title, base).length === 0, `accepts title: ${title} → ${titleProblems(title, base)}`)

for (const title of ['Fix: keep the queue', 'bugfix: keep the queue', 'Keep the queue', 'Merge the queue fix',
  'fixup! fix(host): x', '', 'release: 2.61.2', '#123 Fix the queue', '# fix: x']) check(titleProblems(title, 'dev').length > 0, `rejects title: ${title}`)

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('commit-msg: all checks passed')
