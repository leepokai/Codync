// Self-check for the image guard: node tools/media-check-test.mjs. Runs it on scratch repositories, its pre-push hook
// through a real `git push`.
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { mediaProblem } from './media-check.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const refused = execFileSync('git', ['ls-files', '-z'], { cwd: ROOT, encoding: 'utf8' }).split('\0').filter((path) => mediaProblem(path, 1))
check(refused.length === 0, `every picture in the repository is allowed: ${refused}`)

for (const path of ['shot.png', 'docs/shot.PNG', 'docs/screenshots/new.png', 'docs/reviews/x/a.jpg', 'apps/desktop/src/a.webm',
  'host/src/a.heic', 'marketing/app-store-screenshots/a.png', 'x/web/public/a.png']) check(mediaProblem(path, 1), `refuses ${path}`)
for (const path of ['docs/shot.md', 'apps/desktop/src/renderer/assets/a.svg', 'apps/ios/Resources/Assets.xcassets/AppIcon.appiconset/a.png',
  'apps/android/app/src/main/res/drawable/a.webp', 'apps/desktop/resources/icon.icns', 'web/public/screens/a.webp', 'web/app/favicon.ico',
  'marketing/app-store-screenshots/public/a.png', 'host/tests/fixtures/a.png', 'docs/images/a.png', 'docs/screenshots/desktop-macos.png']) {
  check(!mediaProblem(path, 1), `allows ${path}`)
}
check(!mediaProblem('web/public/a.png', 1000000) && mediaProblem('web/public/a.png', 1000001), 'the size limit')

const scratch = mkdtempSync(join(tmpdir(), 'media-check-'))
const repo = join(scratch, 'repo')
const IDENTITY = ['-c', 'user.name=t', '-c', 'user.email=t@t']
const git = (...args) => execFileSync('git', [...IDENTITY, ...args], { cwd: repo, encoding: 'utf8', stdio: 'pipe' }).trim()
const put = (path, text = 'x') => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
const commit = (path, text) => {
  put(path, text)
  git('add', '-f', '.')
  git('commit', '-qm', path)
}
const push = (...args) => {
  const { status, stderr } = spawnSync('git', ['push', '-q', 'origin', ...args], { cwd: repo, encoding: 'utf8' })
  return { ok: status === 0, stderr }
}
const range = (base, head) => spawnSync('node', ['tools/media-check.mjs', '--range', base, head], { cwd: repo, encoding: 'utf8' })

try {
  mkdirSync(repo)
  git('init', '-q', '-b', 'dev')
  execFileSync('git', ['init', '-q', '--bare', join(scratch, 'origin.git')])
  git('remote', 'add', 'origin', join(scratch, 'origin.git'))
  // The hook's other check, the push guard (and the scripts it loads), lets a push to a local remote through.
  const hook = ['.githooks/pre-push', 'tools/push-guard.py', 'tools/pr-gate.py', 'tools/host-tests.py', 'tools/mac-walk.py']
  for (const path of ['tools/media-check.mjs', 'tools/media-policy.json', ...hook]) {
    mkdirSync(dirname(join(repo, path)), { recursive: true })
    copyFileSync(join(ROOT, path), join(repo, path))
  }
  // A picture from before the rule, already on the remote: nothing pushed later is blamed for it.
  commit('old/legacy.png', 'legacy')
  git('push', '-q', 'origin', 'dev')
  git('config', 'core.hooksPath', '.githooks')

  git('checkout', '-qb', 'feat')
  commit('web/public/ok.png', 'art')
  commit('old/legacy.txt')
  let result = push('feat')
  check(result.ok, `site artwork passes: ${result.stderr}`)

  commit('docs/notes.pdf/readme.md')
  result = push('feat')
  check(result.ok, `a folder named like a picture passes: ${result.stderr}`)
  git('update-ref', '-d', 'refs/remotes/origin/dev')
  git('update-ref', '-d', 'refs/remotes/origin/feat')
  commit('b.txt')
  result = push('feat')
  check(result.ok, `a clone with no remote branches isn't blamed for old pictures: ${result.stderr}`)
  git('fetch', '-q', 'origin')

  commit('docs/shot.png', 'shot')
  result = push('feat')
  check(!result.ok && result.stderr.includes('docs/shot.png') && result.stderr.includes('--attach'), `refuses a screenshot and names the fix: ${result.stderr}`)
  git('rm', '-q', 'docs/shot.png')
  git('commit', '-qm', 'remove it')
  result = push('feat')
  check(!result.ok && result.stderr.includes('docs/shot.png'), `refuses a screenshot deleted again in a later commit: ${result.stderr}`)
  let ci = range('dev', 'feat')
  check(ci.status === 1 && ci.stderr.includes('docs/shot.png'), `CI finds it too: ${ci.stderr}`)
  git('reset', '-q', '--hard', 'origin/feat')
  ci = range('dev', 'feat')
  check(ci.status === 0, `CI passes a clean branch: ${ci.stderr}`)

  commit('web/public/big.png', 'x'.repeat(1000001))
  result = push('feat')
  check(!result.ok && result.stderr.includes('limit 1000000'), `refuses a picture past the limit: ${result.stderr}`)
  git('reset', '-q', '--hard', 'origin/feat')

  commit('docs/shot.png', 'renamed')
  git('mv', 'docs/shot.png', 'docs/shot.txt')
  git('commit', '-qm', 'rename it')
  ci = range('dev', 'feat')
  check(ci.status === 1 && ci.stderr.includes('docs/shot.png'), `finds a screenshot renamed to another type: ${ci.stderr}`)
  git('reset', '-q', '--hard', 'origin/feat')

  // Merging dev brings in its files; only what the branch adds counts.
  git('checkout', '-q', 'dev')
  commit('web/public/from-dev.png', 'dev')
  git('push', '-q', 'origin', 'dev')
  git('checkout', '-q', 'feat')
  git('merge', '-q', '--no-edit', 'dev')
  result = push('feat')
  check(result.ok, `a merge of dev passes: ${result.stderr}`)
  git('merge', '-q', '--no-commit', '--no-ff', '-s', 'ours', git('commit-tree', 'dev^{tree}', '-p', 'dev', '-m', 'side'))
  commit('docs/in-merge.png', 'evil')
  result = push('feat')
  check(!result.ok && result.stderr.includes('docs/in-merge.png'), `refuses a screenshot added in a merge commit: ${result.stderr}`)
  git('reset', '-q', '--hard', 'origin/feat')

  // How screenshots used to be pushed: a commit with no parent, made without touching the worktree.
  const blob = execFileSync('git', ['hash-object', '-w', '--stdin'], { cwd: repo, encoding: 'utf8', input: 'orphan' }).trim()
  const tree = execFileSync('git', ['mktree'], { cwd: repo, encoding: 'utf8', input: `100644 blob ${blob}\tshot.png\n` }).trim()
  const orphan = git('commit-tree', tree, '-m', 'shots')
  for (const branch of ['pr-assets/x', 'pr-assets/x/y', 'pictures']) {
    result = push(`${orphan}:refs/heads/${branch}`)
    check(!result.ok && result.stderr.includes('shot.png'), `refuses an orphan commit on ${branch}: ${result.stderr}`)
  }
  result = push('feat:refs/heads/pr-assets/x')
  check(!result.ok && result.stderr.includes('a branch for screenshots'), `refuses the branch name whatever it holds: ${result.stderr}`)
  result = push('feat:refs/heads/fix/pr-assets-docs')
  check(result.ok, `a branch that only mentions it passes: ${result.stderr}`)

  // Old screenshot branches can still be deleted.
  git('push', '-q', '--no-verify', 'origin', `${orphan}:refs/heads/pr-assets/old`)
  result = push('--delete', 'pr-assets/old')
  check(result.ok, `deleting one passes: ${result.stderr}`)
} finally {
  rmSync(scratch, { recursive: true, force: true })
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('media check: all checks passed')
