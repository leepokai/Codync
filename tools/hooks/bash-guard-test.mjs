// Self-check for the Bash guard hook: node tools/hooks/bash-guard-test.mjs
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { androidHere, bootsSimulator, holdsTooLong, pollsCi, selfMatching, skipsHooks, skipsPackageChecks, strayXcodeBuild } from './bash-guard.mjs'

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
  'pkill -x my-test-worker',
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

// The command a line runs is found behind whatever starts it: every rule reads the same programs.
for (const start of [
  'sudo -u root', 'sudo -nu root --', 'sudo --user root -g wheel A=b', 'sudo --user=root', '/usr/bin/sudo -E', 'doas -u root',
  'env -u HOME', 'env -i -u A -u B C=d', 'env -C /tmp', 'env --unset A --chdir=/tmp', '/usr/bin/env', 'env -S "-u A B=c"',
  'nice', 'nice -n 10', 'nice -n10', 'nice -10', '/usr/bin/nice --adjustment 10',
  'timeout 60', 'timeout -vk 5 60', 'gtimeout --signal=INT 60', 'nohup', 'exec -a other', 'command -p', 'time -p', '/usr/bin/time -o /tmp/t',
  'lockf -k /tmp/x.lock', 'lockf -kt 0 /tmp/x.lock nice -n 10', 'flock -w 5 /tmp/x.lock',
  'echo x | xargs', 'echo x | xargs -0 -n 1 -P 4', 'echo x | xargs -I {}',
  'caffeinate -i -t 60', 'taskpolicy -c background', 'arch -arm64e', 'arch -arch x86_64', 'xcrun --sdk iphoneos', 'stdbuf -o L', 'setsid -w', 'ionice -c 2 -n 7',
  'noglob', 'nocorrect', 'builtin', '2>/dev/null', '> /tmp/log', 'nohup 2>&1 >/tmp/log', 'cat <<<EOF\n',
]) {
  check(selfMatching(`${start} pkill -f vite`), `refuses behind a start: ${start} pkill -f vite`)
  check(skipsHooks(`${start} git commit --no-verify -m x`), `refuses behind a start: ${start} git commit --no-verify`)
  check(!selfMatching(`${start} pkill -x vite`) && !skipsHooks(`${start} git commit -m "no --no-verify"`), `allows behind a start: ${start}`)
}
for (const shell of ['/bin/bash -c', 'bash -o pipefail -c', 'bash -euo pipefail -c', 'zsh +e -lc', 'dash -c', 'ksh -c', 'bash --rcfile /tmp/rc -c', 'bash -c -e', 'sudo -u root sh -c', 'eval', 'flock /tmp/x.lock -c', 'echo x | xargs -n 1 sh -c']) {
  check(skipsHooks(`${shell} "cd host && git push --no-verify"`), `refuses inside a shell's text: ${shell}`)
  check(!skipsHooks(`${shell} "echo git push --no-verify"`), `allows inside a shell's text: ${shell}`)
}
check(strayXcodeBuild('bash -o pipefail tools/xcodebuild.sh -scheme iOS build'), 'reads a script behind a shell option with a value')
for (const ok of [
  'lockf -k /tmp/x.lock nice -n 10 cargo nextest run --workspace',
  'lockf -k /tmp/x.lock nice -n 10 node ../tools/temp-home.mjs cargo test -- --exact push',
  'git ls-files -z | xargs -0 grep -n "git commit --no-verify"',
  'env -u ANTHROPIC_API_KEY claude -p "say pkill -f vite"',
  'sudo -u root launchctl list',
  'command -v xcodebuild',
  'xcrun --sdk iphoneos --find xcodebuild',
  'sudo', 'env', 'env -u', 'env -S', 'xargs -n', 'eval', 'bash -c', 'bash -o', 'flock /tmp/x.lock -c', '>',
  'bash deploy.sh -c "git commit --no-verify"',
]) {
  for (const rule of [selfMatching, skipsHooks, strayXcodeBuild, skipsPackageChecks, pollsCi, holdsTooLong]) check(!rule(ok), `allows: ${ok}: ${rule(ok)}`)
}
check(pollsCi('env -u A sleep 60') && pollsCi('sudo -u root gh run watch 1'), 'refuses waiting behind a start')
check(holdsTooLong('sudo -u root timeout 900 cargo test') && holdsTooLong('gtimeout 900 cargo test'), 'finds the time limit behind a start')
check(!pollsCi('bash -c "sleep 600" &') && !holdsTooLong('timeout 900 bash -c "cargo test" &'), 'a shell in the background keeps its text there')
check(!pollsCi('env -S "sleep 600" &') && pollsCi('env -S "sleep 600"'), 'words split from text stay in the background')

// Text a shell reads, and what other programs run.
const BAD = 'git push --no-verify'
for (const bad of [
  `bash <<'EOF'\ncd host\n${BAD}\nEOF`, `sudo -u root bash -s a <<EOF 2>&1 | tail\n${BAD}\nEOF`, `sh <<< "${BAD}"`, `sh <<<"${BAD}" > /tmp/log`,
  `echo "${BAD}" | sh`, `printf '%s\n' "${BAD}" | bash -s`, `cat <<'EOF' | bash\n${BAD}\nEOF`, `echo "${BAD}" |\n  sh`,
  `find . -name x -exec ${BAD} \\;`, `find . -execdir sh -c "${BAD}" +`, `su -c "${BAD}"`, `su - root --command "${BAD}"`,
  'G="git -C /tmp"; $G push --no-verify', 'S="sudo -u root" && ${S} git push --no-verify',
  `cat <<EOF\n\\"$(${BAD})\\"\nEOF`, `bash -c ">&2 echo pushing; ${BAD}"`, `sh -c "2>/dev/null ${BAD}" > /tmp/log`, `nice -n 10 \\\n  ${BAD}`, `# don't stop here\n${BAD}`, `ls # it's fine\n${BAD}`, `echo "\`${BAD}\`"`, `cat <<EOF\n$(${BAD})\nEOF`,
  `git commit -m "$(cat <<'EOF'\nfix: don't stop (here\nEOF\n)" && ${BAD}`,
]) check(skipsHooks(bad), `refuses: ${bad}`)
for (const ok of [
  `cat <<'EOF' > notes.md\n${BAD}\nEOF`, `cat <<'EOF'\n$(${BAD})\n\`${BAD}\`\nEOF`, `cat <<EOF\n\\$(${BAD}) \\\`${BAD}\\\`\nEOF`,
  `cat <<EOF > a.json\n{"run": "ssh host \\"cd x; ${BAD} && ls\\""}\nEOF`, `git commit -m "$(cat <<EOF\nfix: say \\"a; ${BAD} && b\\"\nEOF\n)"`,
  `python3 - <<'EOF'\n${BAD}\nEOF`, `bash tools/x.sh <<'EOF'\n${BAD}\nEOF`, `echo "${BAD}" | grep push`, `echo "${BAD}" || sh`, `cat <<< "${BAD}"`,
  `git commit -m "$(cat <<'EOF'\nfix: say don't use ${BAD}\nEOF\n)" && git push`, `find . -name "${BAD}" -print`, `echo a#b; echo $#`, `# ${BAD}`,
  `git commit -m "docs: name \\\`${BAD}\\\`"`, 'A=\'$A\'; $A push', '$UNKNOWN push --no-verify', '$constructor push --no-verify', 'A=b $toString', 'bash', 'su', 'su -c', 'find . -exec', 'sh <<<', '| sh', 'bash <<EOF',
]) check(!skipsHooks(ok), `allows: ${ok}: ${skipsHooks(ok)}`)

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
check(!pollsCi('sleep 600 > log 2>&1 & echo started'), 'a redirect before & keeps the command in the background')
check(pollsCi('sleep 60 &> log'), 'refuses a sleep with its output sent away')
check(!pollsCi('sleep 600', { background: true }), 'allows a background sleep')
check(pollsCi('gh run watch 1', { background: true }), 'refuses gh run watch in the background too')

// No foreground call holds the agent past the 4 minutes its prompt cache allows; tools/run-long.py waits in pieces.
const RUN = 'python3 tools/run-long.py'
for (const [bad, given] of [
  ['cargo test', 600_000],
  ['until grep -q "^exit=" /tmp/e2e.log; do sleep 10; done', 590_000],
  ['cd host && lockf -k /tmp/x.lock nice -n 10 cargo build 2>&1 | tail -2', 241_000],
  ['timeout 590 cargo test', undefined],
  ['timeout -k 5 10m npm run e2e', undefined],
  ['lockf -k /tmp/x.lock nice -n 10 timeout 900 cargo test', undefined],
  ["timeout 590 sh -c 'until test -e /tmp/x; do sleep 5; done'", undefined],
  // The waiting scripts: a longer budget, or a tool timeout that ends before their answer.
  ['python3 tools/pr-gate.py 12 --watch --budget 540', 600_000],
  ['python3 tools/pr-gate.py 12 --watch', undefined],
  [`${RUN} --budget=900 -- 'cargo test'`, 1_000_000],
  [`cd host && ${RUN} --limit 1800 -- 'cargo test'`, 240_000],
  [`${RUN} --wait /tmp/codync-run-x`, undefined],
]) check(holdsTooLong(bad, { timeout: given }), `refuses at ${given}: ${bad}`)
for (const [ok, given] of [
  ['cargo test', undefined],
  ['cargo test', 240_000],
  ['timeout 240 cargo test', undefined],
  ['timeout 900 npm run build > log 2>&1 &', undefined],
  ['git commit -m "docs: timeout 900 cargo test"', undefined],
  ['python3 tools/pr-gate.py 12', undefined],
  ['python3 tools/pr-gate.py 12 --watch --approve-ci abc', 300_000],
  ['python3 tools/pr-gate.py 12 --watch', 600_000],
  ['python3 tools/pr-gate.py 12 --watch --hold 180', 240_000],
  [`${RUN} --limit 1800 -- 'timeout 900 cargo test'`, 300_000],
  [`${RUN} --limit 1800 -- timeout 900 cargo test --budget 9000`, 300_000],
  [`python3 -I /repo/tools/run-long.py --wait /tmp/codync-run-x`, 300_000],
]) check(!holdsTooLong(ok, { timeout: given }), `allows at ${given}: ${ok}: ${holdsTooLong(ok, { timeout: given })}`)
check(!holdsTooLong('python3 tools/pr-gate.py 12 --watch --budget 6600', { background: true, timeout: 7_200_000 }), 'a top-level session waits longer in the background')
// Android is the cloud's; with a reason given it isn't, and CI is never asked.
for (const bad of [
  './gradlew :app:testDebugUnitTest',
  'cd apps/android && JAVA_HOME=/jdk ./gradlew :app:assembleDebug | tail -5',
  `python3 tools/run-long.py --limit 900 -- 'cd apps/android && ./gradlew :app:lintDebug'`,
  '~/Library/Android/sdk/emulator/emulator -avd codync-x -no-window &',
  'emulator @codync-x',
  "CODYNC_ANDROID_HERE= ./gradlew :app:test",
]) {
  check(androidHere(bad, { env: {} })?.includes('cloud-tests.mjs" --tags'), `refuses: ${bad}`)
  check(!androidHere(bad, { env: { CI: 'true' } }), `passes in CI: ${bad}`)
}
for (const ok of [
  "CODYNC_ANDROID_HERE='the maintainer asked for it' ./gradlew :app:assembleDebug",
  `export CODYNC_ANDROID_HERE='the cloud passes it 5 times, here it fails'; cd apps/android && ./gradlew :app:test`,
  './gradlew --stop',
  './gradlew --version',
  'emulator -list-avds',
  'grep -rn gradlew docs',
  'node tools/cloud-tests.mjs --gradle all',
  'adb devices',
]) check(!androidHere(ok, { env: {} }), `passes: ${ok}`)

for (const bad of [
  'xcrun simctl boot 0A8A572C-9786-4DB3-BE6E-C09C02FCB82D',
  'cd /x && /usr/bin/xcrun simctl boot "iPhone 17" --arch=arm64',
  'SIM=$(cat udid); xcrun simctl bootstatus "$SIM" -b',
  'xcrun simctl bootstatus "Codync a" -cdb | tail -1',
  `${RUN} -- 'xcrun simctl boot "Codync a"'`,
]) {
  check(bootsSimulator(bad, { env: {} }), `refuses: ${bad}`)
  check(!bootsSimulator(bad, { env: { CI: 'true' } }), `passes in CI: ${bad}`)
}
for (const ok of [
  'node tools/ios-simulator.mjs start --window',
  'xcrun simctl bootstatus "Codync a"',
  'xcrun simctl bootstatus "Codync a" -d',
  'xcrun simctl shutdown "Codync b"',
  'xcrun simctl help boot',
  'xcrun simctl spawn "Codync a" launchctl bootstrap -b',
  'git grep -n "simctl boot"',
]) check(!bootsSimulator(ok, { env: {} }), `passes: ${ok}`)

// One number, three files: a script that waits longer than the guard allows would be refused, or cut off.
for (const [file, line] of [['pr-gate.py', /^BUDGET = 240$/m], ['run-long.py', /^WAIT = 240$/m], ['hooks/bash-guard.mjs', /^const LONGEST_WAIT = 240$/m]]) {
  check(line.test(readFileSync(new URL(`../${file}`, import.meta.url), 'utf8')), `${file} waits 240 s, as the others`)
}
// A wrapper with nothing to run (`timeout --version`) is no program, and no crash.
for (const bare of ['timeout --version', 'timeout', 'lockf']) check(!holdsTooLong(bare), `passes: ${bare}`)
// What run-long.py runs is held to the other rules, except that it may sleep.
check(!pollsCi(`${RUN} -- 'until curl -s localhost:1; do sleep 30; done'`), 'a wait loop may sleep inside run-long.py')
check(pollsCi(`${RUN} -- 'gh run watch 1'`), 'no CI polling inside run-long.py')
check(pollsCi(`${RUN} -- gh pr checks 1 --watch`), 'nor as separate words')
check(selfMatching(`python3 -I tools/run-long.py --limit 9 -- 'pkill -f "serve --port 1"'`), 'no self-matching pkill inside run-long.py')
check(skipsHooks(`${RUN} -- git commit --no-verify -m x`), 'no skipped hooks inside run-long.py')
check(strayXcodeBuild(`${RUN} -- 'xcodebuild -scheme iOS build'`), 'no stray Apple build inside run-long.py')

// As Claude Code runs it: JSON on stdin, exit 2 and a message naming the fix.
const hook = fileURLToPath(new URL('./bash-guard.mjs', import.meta.url))
const call = (command, env = process.env) => spawnSync(process.execPath, [hook], { env, input: JSON.stringify({ tool_name: 'Bash', tool_input: { command } }), encoding: 'utf8' })
for (const command of ['pkill -x "Codync Dev"', 'killall Codync', 'sudo /usr/bin/killall -9 Codync\\ Dev', 'kill $(pgrep -x Codync)', 'pgrep -x "Codync Dev" | xargs kill']) {
  const result = call(command)
  check(result.status === 2 && result.stderr.includes('stop-desktop.sh'), `names the desktop fix: ${command}`)
}
for (const command of ['echo ${(f)files}', 'files=(${(f)"$(git diff --name-only)"})', 'echo "$(ls x" | head)"', "echo 'oops"]) {
  const result = call(command)
  check(result.status === 2 && result.stderr.includes('Bash'), `asks for valid Bash: ${command}`)
}
for (const command of ['pgrep -x "Codync Dev"', 'killall CodyncHelper', 'echo "pkill Codync"', "echo '${(f)files}'", 'echo "$(ls x | head)"', "cat <<'EOF'\n${(f)files}\nEOF", 'git diff --name-only | while IFS= read -r f; do echo "$f"; done']) {
  check(call(command).status === 0, `passes: ${command}`)
}
for (const command of [
  `git commit -m "$(cat <<'EOF'\nfix: don't stop other copies\nEOF\n)"`,
  `echo "$(echo ok # don't run anything else\n)"`,
  `echo $'don\\'t'`,
]) check(call(command).status === 0, `passes literal apostrophes: ${command}`)
let r = call('pkill -f "serve --port 19398"')
check(r.status === 2 && r.stderr.includes('stop-port.mjs'), `hook blocks with the fix: ${r.status} ${r.stderr}`)
r = call('git commit --no-verify -m x')
check(r.status === 2 && r.stderr.includes('pre-commit'), `hook blocks --no-verify: ${r.status} ${r.stderr}`)
// A session or a runner that has the switch or CI set counts as well as a command that names it.
for (const [set, status] of [[{}, 2], [{ CODYNC_ANDROID_HERE: 'the maintainer asked for it' }, 0], [{ CI: 'true' }, 0]]) {
  r = call('./gradlew :app:test', { ...process.env, CI: '', CODYNC_ANDROID_HERE: '', ...set })
  check(r.status === status, `Gradle, with ${JSON.stringify(set)} in the hook's environment: ${r.status} ${r.stderr}`)
}
r = call('gh pr checks 12 --watch')
check(r.status === 2 && r.stderr.includes('pr-gate.py" <pr> --watch'), `hook blocks CI polling with the fix: ${r.status} ${r.stderr}`)
r = spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Bash', tool_input: { command: 'sleep 60', run_in_background: true } }), encoding: 'utf8' })
check(r.status === 0, `hook passes a background sleep: ${r.status} ${r.stderr}`)
r = spawnSync(process.execPath, [hook], { input: JSON.stringify({ tool_name: 'Bash', tool_input: { command: 'cargo test', timeout: 600000 } }), encoding: 'utf8' })
check(r.status === 2 && r.stderr.includes('tools/run-long.py" --limit'), `hook blocks a long foreground call with the fix: ${r.status} ${r.stderr}`)
// From a folder that isn't the checkout (a bot's own), each tool a message names is still there.
for (const [command, name, timeout] of [['pkill -f x', 'stop-port.mjs'], ['gh run watch 1', 'pr-gate.py'], ['cargo test', 'run-long.py', 600_000], ['xcodebuild -scheme iOS build', 'xcodebuild.sh']]) {
  r = spawnSync(process.execPath, [hook], { cwd: tmpdir(), input: JSON.stringify({ tool_name: 'Bash', tool_input: { command, timeout } }), encoding: 'utf8' })
  const path = r.stderr.match(/"(\/[^"]+|[A-Z]:[^"]+)"/)?.[1]
  check(r.status === 2 && path?.endsWith(name) && existsSync(path), `names ${name} by a path that exists: ${r.stderr}`)
}
check(!holdsTooLong(`python3 "/a checkout/tools/run-long.py" --limit 900 -- 'cargo test'`, { timeout: 300_000 }) && !holdsTooLong('python3 "/a checkout/tools/pr-gate.py" 12 --watch', { timeout: 300_000 }), 'knows both waiting scripts by a quoted full path')
r = call('ls')
check(r.status === 0, `hook passes other commands: ${r.status}`)

rmSync(checkout, { recursive: true, force: true })

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('bash guard: all checks passed')
