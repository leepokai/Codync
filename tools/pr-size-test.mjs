// Self-check for repo-lint's `pr-size` (tools/pr-size.mjs): node tools/pr-size-test.mjs. The last cases run the real lint
// on a scratch repository.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { SIZE_LIMIT, sizeOf } from './after-code-change/plan.mjs'
import { NOTE_FROM, prSize, sizeNote } from './pr-size.mjs'
import { changeBase, holds, lint, CHECKS } from './repo-lint.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository, where the commits below would land.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const code = (lines, path = 'host/src/chat/work/mod.rs') => ({ path, lines })
const found = (files, { description = '', branch } = {}) => prSize({ base: { lines: () => files }, description, branch })

check(!found([code(SIZE_LIMIT)]).length, 'the limit itself passes')
const over = found([code(SIZE_LIMIT), code(1, 'apps/ios/App/Push.swift')])
check(over[0]?.includes(`${SIZE_LIMIT + 1} changed lines`) && over[0].includes('host/src/chat/work/mod.rs') && over[1]?.includes('Size: N/A'), `one line more fails and says where the lines are: ${over}`)
check(!prSize({ description: '' }).length, 'a release into main has no base, so no size')

// What a reviewer doesn't read as code never makes a change too big.
for (const path of [
  'docs/features/work.md', 'AGENTS.md', 'web/content/docs/chats.mdx', 'host/tests/work_e2e.rs', 'host/src/chat/team/tests.rs',
  'apps/desktop/src/renderer/views/Chat.test.tsx', 'apps/desktop/e2e/work.spec.ts', 'apps/maestro/chat.yaml', 'tools/pr-gate-test.py',
  'apps/android/app/src/androidTest/kotlin/ChatLayoutTest.kt', 'apps/ios/Kit/Tests/CodyncKitTests/ChatTests.swift', 'host/Cargo.lock',
  'web/package-lock.json', 'apps/Codync.xcodeproj/project.pbxproj', 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages/ja.json',
  'apps/android/app/src/main/res/values/strings.xml', 'web/public/demo/desktop/index.js', 'host/crates/agent/src/native/fixtures/turn.json',
  // Tests in a folder an earlier rule of the plan names, and what stands beside them.
  'relay/test/push.test.ts', 'private-relay/test/harness.ts', 'discord/test/claim.test.ts', 'cloud/test/e2e/relay.e2e.ts', 'web/lib/docs.test.ts',
  'apps/desktop/src/main/channel/relay-channel.test.ts', 'apps/desktop/src/renderer/client/event-batch.test.ts', 'apps/desktop/src/shared/test-support/updater.ts',
  'apps/desktop/native/speech-macos/Tests/HearingTests.swift', 'apps/screen-macos-tests/Sources/Driver.swift', 'apps/android/core/src/testFixtures/kotlin/HostSide.kt',
  'host/src/remote/relay/tests.rs', 'host/src/remote/channel/tests/accounts.rs', 'host/src/screen/helper/tests.rs', 'apps/android/tools/agent_icons_test.py',
]) check(sizeOf([code(9000, path)]).lines === 0, `${path} doesn't count`)
for (const path of ['tools/pr-gate.py', '.github/workflows/host.yml', 'web/app/page.tsx', 'cloud/src/index.ts', 'host/src/prompts/lead.md', '.claude/workflows/release-pr.js',
  'relay/src/push.ts', 'apps/desktop/src/main/channel/relay-channel.ts', 'host/src/remote/relay/mod.rs', 'apps/desktop/src/renderer/lib/latest-only.ts', 'tools/test-phone.mjs']) {
  check(sizeOf([code(7, path)]).lines === 7, `${path} counts`)
}
check(sizeOf([{ ...code(9000), versionOnly: true }]).lines === 0, "a version bump doesn't count")

// The exception is a reason in the description; pull requests that carry reviewed changes need none.
const big = [code(SIZE_LIMIT * 3)]
check(!found(big, { description: '### Notes\r\n\r\nSize: N/A: one rename that only builds as a whole\r\n' }).length, 'a reason lets it through')
for (const line of ['Size: N/A', 'Size: N/A: <why>', 'Size: N/A: big', '<!-- Size: N/A: one rename that only builds as a whole -->', 'Manual: N/A: only a typo']) {
  check(found(big, { description: line }).length === 2, `no reason: ${line}`)
}
for (const branch of ['release/2.65.0', 'dependabot/npm_and_yarn/web/dev/next-17', 'codync/main-dev-release-2-64-3-back-merge']) check(!found(big, { branch }).length, `${branch} passes`)
check(found(big, { branch: 'feat/release-notes' }).length === 2, 'any other branch is measured')

// A commit says early that the branch nears the limit.
check(sizeNote([code(NOTE_FROM - 1)]) === undefined, 'a small branch hears nothing')
check(sizeNote([code(NOTE_FROM)])?.includes('the next one') && sizeNote(big)?.includes('Split it'), `a growing branch is told: ${sizeNote([code(NOTE_FROM)])}`)

// Only CI, which has the description, fails on it.
const rule = CHECKS.find(({ name }) => name === 'pr-size')
check(!holds(rule, {}) && holds(rule, { GITHUB_ACTIONS: 'true' }), 'said in advance here, held in CI')

// The real lint: a part that opens into the branch of the part before it is measured alone.
const repo = mkdtempSync(join(tmpdir(), 'pr-size-'))
try {
  const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
  const part = (name, lines) => {
    git('checkout', '-q', '-b', name)
    const file = join(repo, `host/src/${name}.rs`)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, 'line\n'.repeat(lines))
    git('add', '-A')
    git('commit', '-q', '-m', name)
  }
  const sizes = (base) => lint(repo, { only: 'pr-size', base, description: '' }).flatMap(([, lines]) => lines)[0] ?? ''
  git('init', '-q', '-b', 'dev')
  git('commit', '-q', '--allow-empty', '-m', 'start')
  part('one', 1000)
  part('two', 1000)
  // CI checks out the merge commit of the part and its base.
  git('checkout', '-q', '--detach', 'one')
  git('merge', '-q', '--no-ff', '-m', 'merge', 'two')
  const inCi = (base) => changeBase(repo, { env: { GITHUB_ACTIONS: 'true', GITHUB_BASE_REF: base } })
  check(inCi('one') === git('rev-parse', 'one') && sizes(inCi('one')) === '', `the second part counts only its own lines: ${sizes(inCi('one'))}`)
  check(sizes('dev').startsWith('2000 changed lines'), `both parts in one pull request are too much: ${sizes('dev')}`)
  check(inCi('main') === undefined && inCi('') === undefined, 'a release and a push have no base')
} finally {
  rmSync(repo, { recursive: true, force: true })
}

if (failures) process.exit(1)
console.log('ok')
