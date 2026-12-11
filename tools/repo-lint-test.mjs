// Self-check for the repository lint: node tools/repo-lint-test.mjs. Runs it on a scratch repository.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { lint } from './repo-lint.mjs'

// A git hook runs this with GIT_DIR, GIT_INDEX_FILE and friends pointing at the real repository: without clearing
// them, the scratch repository's init, add and commit would land there (once it committed onto the branch and set
// core.bare in the shared config).
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const repo = mkdtempSync(join(tmpdir(), 'repo-lint-'))
const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8', stdio: 'pipe' })
const write = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
// Replaces what is at `path` (writing through a symlink would change its target).
const replace = (path, text) => {
  rmSync(join(repo, path), { force: true })
  write(path, text)
}
const link = (path, target) => {
  rmSync(join(repo, path), { force: true })
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  symlinkSync(target, join(repo, path))
}
const names = (options) => lint(repo, options).map(([check]) => check.name).sort()

try {
  git('init', '-q')
  link('CLAUDE.md', 'AGENTS.md')
  write('AGENTS.md', 'rule\n'.repeat(100))
  link('web/CLAUDE.md', 'AGENTS.md')
  write('web/AGENTS.md', 'rule\n')
  write('host/src/a.rs', 'tracing::warn!(error = format!("{e:#}"), "x");\nconn.execute("UPDATE t SET error = ?2", p);\nlet r = a % e;\n')
  write('apps/android/app/A.kt', '// The loop only leaves by return.\n@Suppress("UNREACHABLE_CODE")\nval a = 1\n@Suppress("DEPRECATION") fun b() {} // Old API.\n')
  write('apps/project.yml', 'CURRENT_PROJECT_VERSION: 24\n')
  const brands = {
    desktop: ['apps/desktop/src/renderer/components/agent-brands.ts', (gemini) => `  'claude-acp': { color: '#D97757' },\n  gemini: { color: '#9178C7', gradient: 'linear-gradient(to ${gemini}, #4796E3, #9178C7, #C96673)' },\n`],
    ios: ['apps/ios/Kit/Sources/CodyncKit/Design/AgentBrand.swift', () => '"claude-acp": AgentBrand(color: 0xD97757),\n"gemini": AgentBrand(color: 0x9178C7, gradient: [0x4796E3, 0x9178C7, 0xC96673]),\n'],
    android: ['apps/android/app/src/main/kotlin/com/codync/android/AgentIcon.kt', () => '"claude-acp" to AgentBrand(0xFFD97757),\n"gemini" to AgentBrand(0xFF9178C7, listOf(0xFF4796E3, 0xFF9178C7, 0xFFC96673)),\n'],
  }
  for (const [path, text] of Object.values(brands)) write(path, text('top right'))
  write('host/src/prompt/tag.rs', '    Handoff => "handoff",\n    CodyncNote => "codync_note",\n')
  write('host/src/prompt/element.rs', 'format!("<{name}>[Codync: x]")\n')
  // Rust slices and paths, other markup and comments aren't prompt text.
  write('host/src/f.rs', 'fn f(t: &[Task], r: Option<handoff::Reason>) {}\nlet s = "<div><handoffs>";\n/// A `<handoff>` and a [Codync: note].\n')
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'base')
  check(names().length === 0, `a clean tree passes: ${names()}`)
  // A commit that only removes an AGENTS.md leaves the unchanged CLAUDE.md beside it dangling.
  git('rm', '-q', 'web/AGENTS.md')
  check(names({ staged: true }).join() === 'claude-md-link', `a staged AGENTS.md removal checks its CLAUDE.md: ${names({ staged: true })}`)
  git('reset', '-q', 'HEAD', '--', 'web/AGENTS.md')
  git('checkout', '-q', '--', 'web/AGENTS.md')

  // Prompt text outside host/src/prompt: an old bracket header, a quote mark, a Codync tag by hand.
  for (const text of ['let s = "[Codync: hi]";', 'let s = format!("[Task] {t}");', 'let s = "«x»";', 'let s = "</handoff>";', 'if "<codync_note kind" in t:']) {
    write('host/tests/fixtures/g.py', `${text}\n`)
    check(names().join() === 'prompt-format', `flags ${text}: ${names()}`)
  }
  rmSync(join(repo, 'host/tests/fixtures/g.py'))
  // A file waiting for the migration keeps its count of old lines, no more, and is told to lower a count it beat.
  const pending = 'host/crates/network/src/reach.rs'
  write(pending, 'const A: &str = "[Codync: a]";\nconst B: &str = "[Codync: b]";\n')
  check(names().length === 0, `a pending file within its count passes: ${names()}`)
  write(pending, 'const A: &str = "[Codync: a]";\nconst B: &str = "[Codync: b]";\nconst C: &str = "[Codync: c]";\n')
  check(names().join() === 'prompt-format', `one more line fails: ${names()}`)
  write(pending, 'const A: &str = "a";\n')
  check(names().join() === 'prompt-format', `a count left too high fails: ${names()}`)
  rmSync(join(repo, pending))
  write('host/src/b.rs', 'tracing::warn!(error = %e, "x");\ntracing::warn!(error = ?err, "y");\n')
  for (const shorthand of ['tracing::warn!(%error, "x");', 'tracing::debug!(?e, bot = %id, "x");', 'tracing::warn!(err = %e, "x");']) {
    write('host/src/c.rs', `${shorthand}\n`)
    check(names().includes('tracing-error-format'), `flags ${shorthand}`)
  }
  rmSync(join(repo, 'host/src/c.rs'))
  // The brand tables agree on the gradient's direction, written each platform's way.
  write(brands.desktop[0], brands.desktop[1]('bottom'))
  check(names().join() === 'agent-brands,tracing-error-format', `flags a brand that differs: ${names()}`)
  write(brands.desktop[0], brands.desktop[1]('top right'))
  write('apps/android/app/B.kt', 'val x = 1\n@SuppressLint("ViewConstructor")\nclass V\n')
  // A CLAUDE.md is a link to the AGENTS.md beside it: a regular file, an import, a link elsewhere or to a missing file fails.
  for (const [what, make] of [
    ['an import', () => replace('CLAUDE.md', '@AGENTS.md\n')],
    ['a regular file', () => replace('CLAUDE.md', 'AGENTS.md')],
    ['a link elsewhere', () => link('CLAUDE.md', 'docs/AGENTS.md')],
    ['a link to a missing file', () => link('app/CLAUDE.md', 'AGENTS.md')],
  ]) {
    make()
    check(names().join() === 'claude-md-link,suppress-reason,tracing-error-format', `flags ${what}: ${names()}`)
    rmSync(join(repo, 'app'), { recursive: true, force: true })
    link('CLAUDE.md', 'AGENTS.md')
  }
  write('AGENTS.md', 'rule\n'.repeat(111))
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `the working tree, new files too: ${names()}`)
  check(names({ staged: true }).length === 0, `staged reads the index, not the working tree: ${names({ staged: true })}`)

  write('apps/project.yml', 'CURRENT_PROJECT_VERSION: 25\n')
  git('add', '-A')
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `tracked files: ${names()}`)
  check(names({ staged: true }).join() === 'agent-file-length,build-number,suppress-reason,tracing-error-format', `staged: ${names({ staged: true })}`)

  // A commit is checked on its own files: violations already in the tree (say, merged without the hook) don't block it.
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'violations')
  write('docs.md', 'text\n')
  git('add', 'docs.md')
  check(names({ staged: true }).length === 0, `staged checks only the commit's files: ${names({ staged: true })}`)
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `the whole tree still fails: ${names()}`)
  write('AGENTS.md', 'rule\n'.repeat(112))
  git('add', 'AGENTS.md')
  check(names({ staged: true }).join() === 'agent-file-length', `a staged agent file is measured: ${names({ staged: true })}`)
  replace('web/CLAUDE.md', '@AGENTS.md\n')
  git('add', 'web/CLAUDE.md')
  check(names({ staged: true }).join() === 'agent-file-length,claude-md-link', `a staged CLAUDE.md is checked: ${names({ staged: true })}`)
  link('web/CLAUDE.md', 'AGENTS.md')
  git('add', 'web/CLAUDE.md')

  // A merge brings in files checked when they landed: only one that differs from both sides counts.
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'long')
  git('checkout', '-qb', 'side', 'HEAD~2')
  write('host/src/d.rs', 'tracing::warn!(%error, "x");\n')
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'side')
  git('checkout', '-q', '-')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'merge', '-q', '--no-commit', '--no-ff', 'side')
  check(names({ staged: true }).length === 0, `a clean merge passes: ${names({ staged: true })}`)
} finally {
  rmSync(repo, { recursive: true, force: true })
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('repo lint: all checks passed')
