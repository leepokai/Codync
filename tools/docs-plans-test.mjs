// Self-check for repo-lint's `docs-plans` and the commands of tools/docs-plans.mjs: node tools/docs-plans-test.mjs.
// Runs them on a scratch repository.
import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { lint } from './repo-lint.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository, where the commits below would land.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const repo = mkdtempSync(join(tmpdir(), 'docs-plans-'))
const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8', stdio: 'pipe' })
const write = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
const read = (path) => readFileSync(join(repo, path), 'utf8')
const commit = (day) => {
  git('add', '-A')
  execFileSync('git', ['-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'docs'], { cwd: repo, env: { ...process.env, GIT_COMMITTER_DATE: `${day}T12:00:00Z` } })
  return git('rev-parse', 'HEAD').trim()
}
const run = (...args) => spawnSync(process.execPath, [fileURLToPath(new URL('docs-plans.mjs', import.meta.url)), ...args], { cwd: repo, encoding: 'utf8' })
const found = (options) => (lint(repo, { ...options, only: 'docs-plans' })[0]?.[1] ?? []).join('\n')

const readme = '# x\n\n<!-- plans: written by node tools/docs-plans.mjs --index -->\n<!-- /plans -->\n\n[more](#x)\n'
const plan = ({ status = 'building', updated = '2026-12-20', opening = '', decided = '- 2026-12-19: One way. Why: two were confused.', parts = '| First | built | #12 |\n| Second | open | |', after = '' } = {}) =>
  `---\ndescription: Read before you test.\nstatus: ${status}\nupdated: ${updated}\n---\n# Voice | notes\n\n${opening}\n## Contents\n\n- [Goal](#goal)\n\n## Goal\n\nBetter.\n\n## Decided\n\n${decided}\n\n## Parts\n\n| Part | State | Pull request |\n|---|---|---|\n${parts}\n\n## Open decisions\n\nNone.\n\n## Not doing\n\nNone.\n${after}`
const PAGE = 'docs/plans/voice.md'
const problem = (options) => {
  write(PAGE, plan(options))
  run('--index')
  return found()
}

try {
  git('init', '-q')
  write('docs/plans/README.md', readme)
  write('docs/archive/README.md', readme)
  write('docs/features/voice.md', '# Voice\n\nWhy: [plan](../plans/voice.md#decided), [detail](../plans/voice/wire.md "the wire").\n')
  commit('2026-12-20')

  check(!problem(), `a plan in shape passes: ${found()}`)
  check(read('docs/plans/README.md').includes('### Building\n\n| Plan | Updated | When to read it |\n|---|---|---|\n| [Voice \\| notes](voice.md) | 2026-12-20 | Read before you test. |'), `the list names it: ${read('docs/plans/README.md')}`)
  check(!problem({ after: '\n## Wire\n\nAny section after the five.\n' }), 'more sections may follow the five')
  check(!problem({ decided: '- Undated: One way,\n  told on two lines. Why: not recorded.' }), `an undated decision passes: ${found()}`)
  check(!problem({ status: 'proposed', decided: 'None yet.', parts: '| First | open | |' }), `a proposal passes: ${found()}`)

  for (const [options, says] of [
    [{ status: 'planned' }, 'its status is "planned"'],
    [{ updated: '2026-13-01' }, 'no frontmatter `updated'],
    [{ status: 'built', parts: '| First | built | #12 |' }, '--archive voice built'],
    [{ decided: '- One way. Why: x.' }, "doesn't open with its date"],
    [{ decided: '- 2026-12-19: One way.' }, 'has no `Why: `'],
    [{ decided: 'We chose one way.' }, 'lists no decision'],
    [{ parts: '| First | done | #12 |' }, 'a state is open, building, built, dropped'],
    [{ parts: '| First | built | |\n| Second | open | |' }, 'names no pull request'],
    [{ parts: '| First | built | #12 |' }, 'no part is left to build'],
    [{ status: 'approved' }, 'the status is `building`'],
    [{ parts: '| First | open | |' }, 'yet no part is building or built'],
    [{ parts: '' }, 'has no table'],
  ]) check(problem(options).includes(`${PAGE}: `) && found().includes(says), `flags "${says}": ${found()}`)

  write(PAGE, plan().replace('## Goal\n\nBetter.', '## Goal\n'))
  check(found().includes('"Goal" is empty'), `flags an empty section: ${found()}`)
  write(PAGE, plan().replace('## Decided', '## Decisions'))
  check(found().includes('section 2 is "Decisions", not "Decided"'), `flags a section out of place: ${found()}`)
  write(PAGE, '# Voice\n')
  check(found().includes(`${PAGE}: no frontmatter \`status\``), `flags a page without a status: ${found()}`)
  write(PAGE, plan().replace('Read before you test.', 'Read before you build.'))
  check(found().includes("README.md: its list isn't what the plans say"), `flags a list that is behind: ${found()}`)

  // `updated` follows what the plan says, not where its links go, and not a second change on the same day.
  write(PAGE, plan({ after: '\n[a](../features/voice.md)\n' }))
  run('--index')
  const base = commit('2026-12-24')
  write(PAGE, plan({ after: '\n[a](../features/voice.md#voice)\n' }))
  check(!found({ base }), `a moved link needs no new date: ${found({ base })}`)
  write(PAGE, plan({ parts: '| First | built | #12 |\n| Second | building | |' }))
  check(found({ base }).includes('set `updated` to today'), `asks for the date of a change: ${found({ base })}`)
  write(PAGE, plan({ updated: '2026-12-24', parts: '| First | built | #12 |\n| Second | building | |' }))
  run('--index')
  check(!found({ base }), `the new date passes: ${found({ base })}`)
  const sameDay = commit('2026-12-24')
  write(PAGE, plan({ updated: '2026-12-24', parts: '| First | built | #12 |\n| Second, renamed | building | |' }))
  check(!found({ base: sameDay }), `a second change on that day passes: ${found({ base: sameDay })}`)

  // Detail pages say nothing of the status, and stand under their plan.
  write('docs/plans/voice/wire.md', '---\nstatus: building\n---\n# Wire\n\n[plan](../voice.md#goal) [sibling](../other.md)\n')
  check(found().includes('a detail page has no `status`'), `flags a status on a detail page: ${found()}`)
  write('docs/plans/voice/wire.md', '# Wire\n\n[plan](../voice.md#goal) [other](../other.md)\n\n```\n[as is](../other.md)\n```\n')
  write('docs/plans/gone/wire.md', '# Wire\n')
  check(found().includes('there is no docs/plans/gone.md'), `flags a detail page without its plan: ${found()}`)
  rmSync(join(repo, 'docs/plans/gone'), { recursive: true })

  // A plan in a merge conflict, which git lists once for each side, gets one line.
  write(PAGE, plan())
  const blob = git('hash-object', '-w', PAGE).trim()
  git('rm', '-q', '--cached', '--ignore-unmatch', PAGE)
  execFileSync('git', ['update-index', '--index-info'], { cwd: repo, input: [1, 2, 3].map((side) => `100644 ${blob} ${side}\t${PAGE}\n`).join('') })
  run('--index')
  check(read('docs/plans/README.md').split('](voice.md)').length === 2, `one line for a plan in conflict: ${read('docs/plans/README.md')}`)
  git('add', PAGE)

  // A plan nothing names by its path is archived as well.
  write('docs/plans/quiet.md', plan({ status: 'building' }))
  const quiet = run('--archive', 'quiet', 'dropped')
  check(quiet.status === 0 && read('docs/archive/quiet.md').includes('status: dropped'), `archives a plan no file mentions: ${quiet.stderr}`)
  rmSync(join(repo, 'docs/archive/quiet.md'))

  // --archive takes the detail pages, the links to them and theirs along.
  write('docs/plans/other.md', plan({ after: '\n[voice](voice.md) and [its wire](voice/wire.md#x)\n' }))
  write('host/a.rs', '// docs/plans/voice.md, docs/plans/voice/wire.md, docs/plans/voice-calls.md\n')
  write(PAGE, plan({ parts: '| First | built | #12 |', after: '\n[other](other.md)\n' }))
  commit('2026-12-24')
  const moved = run('--archive', 'voice', 'built')
  check(moved.status === 0 && !existsSync(join(repo, 'docs/plans/voice')), `archives, no empty folder left: ${moved.stderr}`)
  check(read('host/a.rs') === '// docs/archive/voice.md, docs/archive/voice/wire.md, docs/plans/voice-calls.md\n', `mentions follow: ${read('host/a.rs')}`)
  check(read('docs/features/voice.md').includes('[plan](../archive/voice.md#decided), [detail](../archive/voice/wire.md "the wire")'), `links to it follow: ${read('docs/features/voice.md')}`)
  check(read('docs/plans/other.md').includes('[voice](../archive/voice.md) and [its wire](../archive/voice/wire.md#x)'), `a sibling's links follow: ${read('docs/plans/other.md')}`)
  check(read('docs/archive/voice.md').includes('[other](../plans/other.md)') && read('docs/archive/voice.md').includes('status: built'), `its own links follow: ${read('docs/archive/voice.md')}`)
  check(read('docs/archive/voice/wire.md') === '# Wire\n\n[plan](../voice.md#goal) [other](../../plans/other.md)\n\n```\n[as is](../other.md)\n```\n', `so do its detail page's: ${read('docs/archive/voice/wire.md')}`)
  check(found().includes('docs/archive/voice.md: a built plan opens with `**Now:** `'), `asks where today's behavior stands: ${found()}`)
  const archived = read('docs/archive/voice.md')
  write('docs/archive/voice.md', archived.replace('\n\n\n## Contents', '\n\n**Now:** [other](../plans/other.md)\n\n## Contents'))
  check(found().includes('opens with `**Now:** `'), 'a link to another plan is no answer')
  write('docs/archive/voice.md', archived.replace('\n\n\n## Contents', '\n\n**Now:** [voice](../features/voice.md),\nand more.\n\n## Contents'))
  run('--index')
  check(!found(), `an archived plan passes: ${found()}`)
  check(read('docs/archive/README.md').includes('| [voice](../features/voice.md), and more. |'), `its row says how it works now: ${read('docs/archive/README.md')}`)
  write('docs/archive/voice.md', plan({ status: 'dropped', parts: '| First | open | |' }))
  check(found().includes('opens with `**Dropped:** ') && found().includes('it is dropped, yet a part is open'), `asks a dropped plan why: ${found()}`)
  rmSync(join(repo, 'docs/archive/voice.md'))
  rmSync(join(repo, 'docs/archive/voice'), { recursive: true })
  write('docs/archive/audit-2026-09-25.md', '# Audit\n')
  write('docs/archive/audit.md', '# Audit\n')
  check(!found().includes('audit-2026') && found().includes('docs/archive/audit.md: no frontmatter `status` (built, dropped)'), `only a dated record needs no status: ${found()}`)
  rmSync(join(repo, 'docs/archive/audit.md'))

  // --new writes a page that passes, and refuses to write over one.
  check(run('--new', 'group-notes', 'Group notes').status === 0 && !found(), `the template passes: ${found()}`)
  check(run('--new', 'group-notes', 'Again').status === 2 && run('--new', 'Group Notes', 'x').status === 2, 'refuses a name that is taken or not kebab-case')
} finally {
  rmSync(repo, { recursive: true, force: true })
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('docs plans: all checks passed')
