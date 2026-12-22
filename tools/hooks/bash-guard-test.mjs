// Self-check for the Bash guard hook: node tools/hooks/bash-guard-test.mjs
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { pollsCi, selfMatching, skipsHooks, skipsPackageChecks, strayXcodeBuild } from './bash-guard.mjs'

// An absolute build/dd counts only inside a checkout (a folder with .git).
const checkout = mkdtempSync(join(tmpdir(), 'bash-guard-'))
mkdirSync(join(checkout, '.git'))

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

for (const bad of [
  'pkill -f "serve --port 19398"',
  'sleep 1; pkill -9 -f codync-host',
  'pkill -fl electron',
  'pkill --full "npm run dev"',
  'kill $(pgrep -f "serve --port 1")',
  'pgrep -f vite | xargs kill',
  'cd /x && pkill -f vite',
  'sudo pkill -f vite',
]) check(selfMatching(bad), `refuses: ${bad}`)
for (const ok of [
  'pkill -x "Codync Dev"',
  'pkill -f "[s]erve --port 19398"',
  'pgrep -fl vite',
  'node tools/stop-port.mjs 19398',
  'kill 1234',
  'git log --format=%f',
  'git commit -m "docs: never pkill -f serve again"',
  'echo "pkill -f vite" > notes.txt',
  'cat <<EOF\nuse stop-port, not pkill -f serve\nEOF',
]) check(!selfMatching(ok), `allows: ${ok}`)

for (const bad of [
  'git commit --no-verify -m "fix: x"',
  'git commit -nm "fix: x"',
  'cd host && git commit -a -n',
  'git merge --no-verify dev',
  'git push --no-verify origin HEAD',
  'git -C /path commit --no-verify -m "a"',
  'git -c k=v commit -n -m x',
  'git -c core.hooksPath=/dev/null commit -m x',
  'GIT_EDITOR=true git commit --no-verify -m x',
  'git commit -m "a (b) c" --no-verify',
  'git commit -s --no-verify -m x',
  'bash -c "git commit --no-verify -m x"',
]) check(skipsHooks(bad), `refuses: ${bad}`)
for (const ok of [
  'git commit -m "fix: say --no-verify is gone"',
  'git commit -m "fix: x -n y"',
  'git log -n 3',
  'git push -n origin HEAD',
  'git diff --name-only',
  'echo git commit --no-verify',
  'git commit -m "fix: say why; git commit --no-verify is refused"',
  'git commit -F - <<EOF\nfix: x\n\ngit commit -n is refused\nEOF',
  'cat > probe.mjs <<EOF\ngit commit --no-verify\nEOF',
  'git commit -uno -m a',
  'git merge -n dev',
]) check(!skipsHooks(ok), `allows: ${ok}`)

for (const bad of [
  'xcodebuild -scheme iOS build',
  'cd apps/ios/Kit && xcodebuild test -scheme CodyncKit-Package',
  'xcrun xcodebuild -derivedDataPath build/dd build',
  'tools/xcodebuild.sh -scheme iOS -derivedDataPath /tmp/dd build',
  '../../../tools/xcodebuild.sh test -derivedDataPath ~/Library/Developer/Xcode/DerivedData/x',
  'DEVELOPER_DIR=x xcodebuild build',
  '( xcodebuild build )',
  'bash tools/xcodebuild.sh -derivedDataPath /tmp/dd build',
  'tools/xcodebuild.sh -scheme iOS build',
  'xcodebuild -scheme iOS -destination x',
  'tools/xcodebuild.sh -scheme iOS -derivedDataPath /tmp/build/dd build',
]) check(strayXcodeBuild(bad), `refuses: ${bad}`)
for (const ok of [
  'tools/xcodebuild.sh -scheme iOS -derivedDataPath build/dd build',
  'cd apps/ios/Kit && ../../../tools/xcodebuild.sh test -derivedDataPath ../../../build/dd',
  'xcodebuild -version',
  'xcodebuild -showsdks',
  'xcodebuild -list -project apps/Codync.xcodeproj',
  'git commit -m "build: never xcodebuild build directly"',
  'DD=build/dd; tools/xcodebuild.sh -derivedDataPath $DD build',
  'tools/xcodebuild.sh -scheme iOS -derivedDataPath "$(pwd)/build/dd" build',
  `tools/xcodebuild.sh -scheme iOS -derivedDataPath ${checkout}/build/dd build`,
  'tools/xcodebuild.sh -scheme iOS -showBuildSettings',
]) check(!strayXcodeBuild(ok), `allows: ${ok}`)

// Xcode's check of package plugins and macros stays on.
for (const bad of [
  'tools/xcodebuild.sh -skipPackagePluginValidation -scheme iOS -derivedDataPath build/dd build',
  'cd apps/ios/Kit && ../../../tools/xcodebuild.sh test -derivedDataPath ../../../build/dd -skipMacroValidation',
  'xcodebuild -resolvePackageDependencies -packageFingerprintPolicy warn',
  'defaults write com.apple.dt.Xcode IDESkipPackagePluginFingerprintValidatation -bool YES',
  'swift build --disable-sandbox',
  // As builds are started on a shared computer: under nice, a time limit or a lock.
  'nice -n 10 tools/xcodebuild.sh build -skipPackagePluginValidation -derivedDataPath build/dd',
  'timeout -k 5 600 tools/xcodebuild.sh build -skipMacroValidation -derivedDataPath build/dd',
  'lockf -k -t 0 /tmp/build.lock nice -n 10 swift build --disable-sandbox',
]) check(skipsPackageChecks(bad), `refuses: ${bad}`)
for (const ok of [
  'tools/xcodebuild.sh -scheme iOS -derivedDataPath build/dd build',
  'git grep -n skipPackagePluginValidation',
  'xcodebuild -resolvePackageDependencies -packageFingerprintPolicy strict',
  'defaults read com.apple.dt.Xcode',
  'swift test',
  'nice -n 10 tools/xcodebuild.sh -scheme iOS -derivedDataPath build/dd build',
]) check(!skipsPackageChecks(ok), `allows: ${ok}`)

// CI is waited for by pr-gate.py --watch; nothing polls it from the model or sleeps in the foreground.
for (const bad of [
  'sleep 30',
  'sleep 540 && gh pr checks 12',
  'sleep 1m',
  'sleep 20 10',
  'cd x; sleep 0.5h',
  'gh pr checks 1054 --watch',
  'timeout 600 gh pr checks 12 --watch --fail-fast',
  'gh run watch 123 --exit-status',
  'timeout -s INT 540 gh run watch 1',
  'gh event listen --resource https://github.com/a/b/pull/1 --event x',
  'bash -c "gh run watch 1"',
  'until gh pr checks 1; do sleep 60; done',
  'while true; do gh pr view 1; sleep 45; done',
  'if true; then gh run watch 3; fi',
  '{ sleep 90; }',
]) check(pollsCi(bad), `refuses: ${bad}`)
for (const ok of [
  'sleep 5',
  'sleep 29',
  'python3 tools/pr-gate.py 1054 --watch --approve-ci abc',
  'python3 tools/pr-gate.py --run 99 --watch',
  'gh pr checks 1054',
  'gh run view 123 --log-failed',
  'git commit -m "docs: never gh run watch"',
  'echo "sleep 600"',
  'mkfifo win.in; (sleep 100000 > win.in &)',
  'sleep 600 & echo started',
]) check(!pollsCi(ok), `allows: ${ok}`)
check(pollsCi('sleep 60 && echo done'), 'refuses a sleep before &&')
check(pollsCi('sleep 60 2>&1'), 'refuses a sleep with a redirect')
check(!pollsCi('sleep 600', { background: true }), 'allows a background sleep')
check(pollsCi('gh run watch 1', { background: true }), 'refuses gh run watch in the background too')

// As Claude Code runs it: JSON on stdin, exit 2 and a message naming the fix.
const hook = fileURLToPath(new URL('./bash-guard.mjs', import.meta.url))
const call = (command) => spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Bash', tool_input: { command } }), encoding: 'utf8' })
let r = call('pkill -f "serve --port 19398"')
check(r.status === 2 && r.stderr.includes('stop-port.mjs'), `hook blocks with the fix: ${r.status} ${r.stderr}`)
r = call('git commit --no-verify -m x')
check(r.status === 2 && r.stderr.includes('pre-commit'), `hook blocks --no-verify: ${r.status} ${r.stderr}`)
r = call('gh pr checks 12 --watch')
check(r.status === 2 && r.stderr.includes('pr-gate.py <pr> --watch'), `hook blocks CI polling with the fix: ${r.status} ${r.stderr}`)
r = spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Bash', tool_input: { command: 'sleep 60', run_in_background: true } }), encoding: 'utf8' })
check(r.status === 0, `hook passes a background sleep: ${r.status} ${r.stderr}`)
r = call('ls')
check(r.status === 0, `hook passes other commands: ${r.status}`)

rmSync(checkout, { recursive: true, force: true })

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('bash guard: all checks passed')
