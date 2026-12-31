#!/usr/bin/env node
// Claude Code PreToolUse hook for Bash (.claude/settings.json): refuses the commands AGENTS.md rules out, with the
// fix in the message. Exit 2 shows the message to the agent, which then uses the fix it names.
// - `pkill -f "serve --port 19398"` also matches the shell running it (its own command line holds the pattern),
//   kills that shell and leaves the tool call hanging: once for 7.7 hours.
// - `git commit --no-verify` and `git push --no-verify` skip the hooks' checks CI would fail on anyway.
// - Apple builds go through tools/xcodebuild.sh to build/dd only, so macOS never launches a stale copy.
// - Xcode asks before it runs a package plugin or macro nobody reviewed; nothing turns that off.
// - CI is waited for by `tools/pr-gate.py --watch`, never polled from the model: each wake re-reads the whole context
//   (about 182k tokens a wake on 83 threads, 2026-12-15) for a few hundred bytes of news.
// - No foreground call holds the agent for more than 4 minutes: a workflow step's or subagent's prompt cache lives 5,
//   so after a longer one its whole context is written again. tools/run-long.py waits in pieces, stopping nothing.
// - An iPhone simulator nobody uses is shut down (tools/open-simulators.mjs), so a `simctl` command counts as a use of
//   the one it asks. One that was shut down is named here with the command that opens it: simctl itself only says "Timeout
//   waiting for screen surfaces", after a minute.
// - Only so many simulators are open at once, so tools/ios-simulator.mjs opens them, which waits for a place.
// - Android is built and tested in cloud CI, on no computer of ours (tools/android-here.mjs). Said here, before Gradle's
//   Java starts: apps/android/settings.gradle.kts refuses too, and leaves an idle one behind.
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { SWITCH, androidRefusal } from '../android-here.mjs'

// The messages name the tools by full path: a bot's Bash calls stay in its own folder, which has no tools/.
const ROOT = fileURLToPath(new URL('../../', import.meta.url))
const quoted = (path) => `"${path}"`
const tool = (name) => quoted(join(ROOT, 'tools', name))

const BOOT_FIX = 'Open it with `node ' + tool('ios-simulator.mjs') + ' start [sandbox name]` (this worktree\'s own without a name), which returns its udid once it is up: when too many are open it shuts down one nobody uses, or waits.'
const PKILL_FIX = 'Stop it by port or PID instead: `node ' + tool('stop-port.mjs') + ' <port>` (or `--sandbox` for this worktree\'s `npm run dev`), `kill <pid>` of a process you started, or `pkill -x <exact process name>`. If a pattern is unavoidable, bracket its first letter so it cannot match your own shell: `pkill -f "[s]erve --port 19398"`.'
const NO_VERIFY_FIX = 'Fix what the hook (pre-commit, pre-push) reports and run it again (docs/guides/development.md#pre-commit-checks); a check that is wrong gets fixed in .githooks, not skipped.'
const WAIT_FIX = 'Wait without polling (docs/guides/clean-code.md#waiting-for-ci): a pull request\'s CI and reviews with `python3 ' + tool('pr-gate.py') + ' <pr> --watch --approve-ci <sha>`, one workflow run with `python3 ' + tool('pr-gate.py') + ' --run <id> --watch`; each prints one line once there is something to decide, and while that line says waiting or error you run its `rerun=` command again. In a workflow step or a subagent run it in the foreground with the Bash tool\'s timeout at 300000 (you are not woken when a background command ends); in a top-level session you may run it with run_in_background, `--budget 6600` and a 7200000 ms timeout. To wait for a reviewer\'s answer: `--watch --hold 180`.'
const LONG_FIX = 'Run it as `python3 ' + tool('run-long.py') + ' --limit <seconds> -- \'<command>\'` with the Bash tool\'s timeout at 300000: it goes on in the background, the call returns when it ends or after 4 minutes, and while its line says running you run its `rerun=` command again, one call a turn; only --limit stops it. To wait for a lock, a log or a server: `-- \'until <check>; do sleep 5; done\'`. A top-level session may use run_in_background instead (docs/guides/clean-code.md#waiting-for-anything-else).'
const XCODEBUILD_FIX = 'Build through `' + tool('xcodebuild.sh') + '` (same arguments, shared compile cache) with `-derivedDataPath build/dd` (or `<worktree>/build/dd`): docs/guides/xcode-build-cache.md.'
const TRUST_FIX = 'Leave it out: a package plugin or macro runs code on this computer, and Xcode runs only the ones we reviewed (tools/swift-plugins.json). When a build stops at "Validate plug-in", read what that plugin runs, then list it there: docs/guides/dependency-updates.md#package-plugins.'

// `<<EOF`, `<<-'EOF'`: the body that follows is text, not commands.
const HEREDOC = /^<<-?\s*(['"]?)([A-Za-z_]\w*)\1/

/** The heredoc body that starts at `i` and ends at its `delimiter` line, and where the text goes on after it. */
const heredocBody = (text, i, delimiter) => {
  const lines = text.slice(i).split('\n')
  const end = lines.findIndex((line) => line.trim() === delimiter)
  if (end < 0) return { body: text.slice(i), next: text.length }
  return { body: lines.slice(0, end).join('\n'), next: Math.min(text.length, i + lines.slice(0, end + 1).join('\n').length + 1) }
}

/** Index of the `)` closing the `(` at `open`, or the end of `text`. */
const closing = (text, open) => {
  let depth = 0
  let quote = null
  const heredocs = []
  for (let i = open; i < text.length; i++) {
    const c = text[i]
    const heredoc = c === '<' && !quote && text.slice(i).match(HEREDOC)
    if (heredoc) {
      heredocs.push(heredoc[2])
      i += heredoc[0].length - 1
    } else if (!quote && text.startsWith('<<<', i)) i += 2
    else if (c === '\n' && heredocs.length) {
      for (const delimiter of heredocs.splice(0)) i = heredocBody(text, i + 1, delimiter).next - 1
    } else if (quote) {
      if (c === quote) quote = null
      else if (c === '\\' && quote === '"') i++
    } else if (c === "'" || c === '"') quote = c
    else if (c === '\\') i++
    else if (c === '(') depth++
    else if (c === ')' && --depth === 0) return i
  }
  return text.length
}

/**
 * The simple commands in a shell command line, each as its words with the quotes taken off: split at `;`, `&`, `|`,
 * newlines, parentheses and backticks. Quoted text stays one word, so a commit message or an echo that only mentions
 * a command runs nothing; a `$( … )` or backticks are also read as commands of their own. A command keeps what it reads:
 * `stdin`, the body of its heredoc, and `piped`, the command before its `|`.
 */
export const parse = (text, syntax) => {
  const checkExpansion = (i) => {
    if (syntax && text.startsWith('${(f)', i)) syntax.zsh = true
  }
  const commands = []
  let words = []
  let word = null
  // The command ends in a lone `&`: the shell runs it in the background.
  let background = false
  let piped
  const add = (part) => { word = (word ?? '') + part }
  const endWord = () => {
    if (word !== null) words.push(word)
    word = null
  }
  const endCommand = () => {
    endWord()
    if (words.length) {
      commands.push(Object.assign(words, { background, piped }))
      piped = undefined
    }
    words = []
    background = false
  }
  // A `$( … )` starting at `i`: its commands count, and its text stays in the word.
  const substitution = (i) => {
    const end = closing(text, i + 1)
    commands.push(...parse(text.slice(i + 2, end), syntax))
    add(text.slice(i, end + 1))
    return end + 1
  }
  // Backticks inside double quotes, the same way.
  const backticks = (i) => {
    const [whole, inner] = text.slice(i).match(/^`((?:\\.|[^`\\])*)`/s) ?? [text[i], '']
    commands.push(...parse(inner.replaceAll('\\`', '`')))
    add(whole)
    return i + whole.length
  }
  const heredocs = []
  let i = 0
  while (i < text.length) {
    const c = text[i]
    if (c === '$') checkExpansion(i)
    if (c === '\\') {
      // Before a newline it only continues the line.
      if (text[i + 1] !== '\n') add(text[i + 1] ?? '')
      i += 2
    } else if (c === '#' && word === null) {
      const eol = text.indexOf('\n', i)
      i = eol < 0 ? text.length : eol
    } else if (c === "'") {
      const end = text.indexOf("'", i + 1)
      if (syntax && end < 0) syntax.unpaired = true
      add(text.slice(i + 1, end < 0 ? text.length : end))
      i = end < 0 ? text.length : end + 1
    } else if (c === '"') {
      add('')
      i++
      while (i < text.length && text[i] !== '"') {
        if (text[i] === '$') checkExpansion(i)
        if (text[i] === '\\' && i + 1 < text.length) {
          add(text[i + 1])
          i += 2
        } else if (text.startsWith('$(', i)) i = substitution(i)
        else if (text[i] === '`') i = backticks(i)
        else add(text[i++])
      }
      if (syntax && i >= text.length) syntax.unpaired = true
      i++
    } else if (text.startsWith('$(', i)) i = substitution(i)
    else if (text.startsWith('<<<', i)) {
      // A here-string: its text is on this line, and no body follows.
      add('<<<')
      i += 3
    } else if (HEREDOC.test(text.slice(i))) {
      const [whole, quote, delimiter] = text.slice(i).match(HEREDOC)
      endWord()
      heredocs.push({ delimiter, quote, reader: words })
      i += whole.length
    } else if (c === '\n') {
      endCommand()
      i++
      for (const { delimiter, quote, reader } of heredocs.splice(0)) {
        const { body, next } = heredocBody(text, i, delimiter)
        reader.stdin = body
        // Without quotes around the delimiter the shell fills the body in as it does a double-quoted text, in which a
        // `"` is only a character, and so is a `\` before one.
        if (!quote) commands.push(...parse(`"${body.replace(/(\\*)"/g, (_, slashes) => `${slashes}${slashes.length % 2 ? '\\' : ''}\\"`)}"`).slice(0, -1))
        i = next
      }
    } else if (c === '&' && ('<>'.includes(text[i - 1] || ' ') || text[i + 1] === '>')) {
      // `2>&1`, `&> log`: part of a redirect, which ends no command.
      add(text[i++])
    } else if (';&|()`'.includes(c)) {
      // `a & b` and `a | b`, not `a && b` or `a || b`.
      const alone = text[i - 1] !== c && text[i + 1] !== c
      background = c === '&' && alone
      const feeds = c === '|' && alone ? words : undefined
      endCommand()
      piped = feeds
      i++
    } else if (/\s/.test(c)) {
      endWord()
      i++
    } else add(text[i++])
  }
  endCommand()
  return commands
}

const ASSIGNMENT = /^([A-Za-z_]\w*)=(.*)$/s
// A redirect before the program (`2>/dev/null …`); with nothing after the arrow its file is the next word. A word
// with a space after its arrow is quoted text that starts with one (`sh -c ">&2 echo …"`), not a redirect.
const REDIRECT = /^(?:\d+|&)?(?:<<<|(?:<>|>>|<|>)(?!.*\s))(.*)$/s
// Words that run what follows them, with what they take before it: `letters`, their one-letter options with a value
// (`-n 10`, `-n10`, last in a cluster: `-kt 0`), `values`, their longer ones (`--signal INT`, not `--signal=INT`),
// `operands`, their own leading words (`timeout 600 …`, `lockf <file> …`). Two take a command as text: `splits`, an
// option whose text becomes words before the others, and `shell`, one after the operands whose text a shell runs.
// Shell keywords that start a command (`until …; do sleep 60; done`) count the same way.
const WRAPPERS = new Map(Object.entries({
  sudo: { letters: 'aCcDghpRrTtUu', values: ['--auth-type', '--close-from', '--login-class', '--chdir', '--group', '--host', '--prompt', '--chroot', '--role', '--command-timeout', '--type', '--other-user', '--user'] },
  doas: { letters: 'aCu' },
  env: { letters: 'aCPu', values: ['--argv0', '--chdir', '--unset'], splits: /^(?:-[0iv]*S|--split-string(?:=|$))(.*)$/s },
  exec: { letters: 'a' },
  time: { letters: 'fo', values: ['--format', '--output'] },
  nice: { letters: 'n', values: ['--adjustment'] },
  timeout: { letters: 'ks', values: ['--signal', '--kill-after'], operands: 1 },
  lockf: { letters: 't', operands: 1 },
  flock: { letters: 'Ew', values: ['--wait', '--timeout', '--conflict-exit-code'], operands: 1, shell: /^(?:-c|--command(?:=|$))(.*)$/s },
  xargs: { letters: 'adEIJLnPRSs', values: ['--arg-file', '--delimiter', '--max-args', '--max-procs', '--max-chars', '--process-slot-var'] },
  xcrun: { values: ['-sdk', '--sdk', '-toolchain', '--toolchain'] },
  arch: { values: ['-arch', '-d', '-e'] },
  caffeinate: { letters: 'tw' },
  taskpolicy: { letters: 'cdgjlmpSt' },
  stdbuf: { letters: 'eio', values: ['--input', '--output', '--error'] },
  ionice: { letters: 'cnPpu', values: ['--class', '--classdata', '--pid', '--pgid', '--uid'] },
  ...Object.fromEntries(['command', 'builtin', 'nohup', 'setsid', 'noglob', 'nocorrect', 'do', 'then', 'else', 'elif', 'while', 'until', 'if', '{', '!'].map((name) => [name, {}])),
}))
WRAPPERS.set('gtimeout', WRAPPERS.get('timeout'))
const SHELLS = new Set(['bash', 'sh', 'zsh', 'dash', 'ksh'])
// A shell's own options with a value, as in WRAPPERS.
const SHELL_OPTIONS = { letters: 'Oo', values: ['--rcfile', '--init-file'] }

/** `words` without its redirects (`> log`, `2>&1`, `<<< text`). */
const withoutRedirects = (words) => words.filter((word, at) => !REDIRECT.test(word) && words[at - 1]?.match(REDIRECT)?.[1] !== '')

/** The text a command reads, as far as its line tells: its here-string or heredoc, or what is printed into it. */
const textRead = (words) => {
  const at = words.findIndex((word) => word.startsWith('<<<'))
  if (at >= 0) return words[at].slice(3) || words[at + 1]
  if (words.stdin !== undefined || !words.piped) return words.stdin
  const [name, ...args] = words.piped
  if (name === 'echo') return args.filter((arg) => !/^-[neE]+$/.test(arg)).join(' ')
  return name === 'printf' ? args.join('\n') : words.piped.stdin
}

/** How many words the option `word` (`-x…`, `+x…`, `--x…`) takes, its value included. */
const optionWords = (word, { letters = '', values = [] }) => {
  if (values.includes(word)) return 2
  if (word.startsWith('--')) return 1
  // In a cluster the first letter with a value takes the rest of the word, or the next one when nothing is left.
  const at = [...word].findIndex((letter, i) => i > 0 && letters.includes(letter))
  return at === word.length - 1 ? 2 : 1
}

/** What the shell at `k` of `words` runs: `script`, a script's words, or else `text`, its `-c` text or the text it reads. */
const shellRuns = (words, k) => {
  const args = withoutRedirects(words.slice(k + 1))
  let at = 0
  let given = ''
  for (; /^[-+]/.test(args[at] ?? ''); at += optionWords(args[at], SHELL_OPTIONS)) {
    if (/^-[A-Za-z]/.test(args[at])) given += args[at]
  }
  if (given.includes('c')) return { text: args[at] }
  if (given.includes('s') || at >= args.length) return { text: textRead(words) }
  return { script: args.slice(at) }
}

/**
 * The programs a command line runs, as `{ name, args, vars }`: past `VAR=value` words and wrappers, a shell's script
 * (`bash tools/x.sh`), its `-c` text or the text it reads as commands of their own. `vars` holds the variables set so
 * far, `limit` the duration of the `timeout` it runs under.
 */
export const programs = (text, vars = {}) => parse(text).flatMap((words) => programsOf(words, vars))

const programsOf = (words, vars) => {
  let k = 0
  let limit
  const own = { ...vars }
  // A command line given as text, run where this one runs.
  const inText = (text = '') => programs(text, own).map((one) => ({ ...one, background: one.background || words.background, limit: one.limit ?? limit }))
  // Puts the words of `text` in place of `count` words at `k`.
  const splitIn = (text, count) => {
    const { background, stdin, piped } = words
    words = Object.assign(words.toSpliced(k, count, ...parse(text).flat()), { background, stdin, piped })
  }
  for (;;) {
    for (; k < words.length; k++) {
      const assignment = words[k].match(ASSIGNMENT)
      const redirect = words[k].match(REDIRECT)
      if (assignment) own[assignment[1]] = assignment[2]
      else if (!redirect) break
      else if (!redirect[1]) k++
    }
    // A program held in a variable set on this line (`G="git -C x"; $G push`).
    const name = words[k]?.match(/^\$\{?([A-Za-z_]\w*)\}?$/)?.[1]
    const held = Object.hasOwn(own, name) && own[name]
    if (held && !held.includes('$')) {
      splitIn(held, 1)
      continue
    }
    const wrapper = basename(words[k] ?? '')
    const takes = WRAPPERS.get(wrapper)
    if (!takes) break
    k++
    while (words[k]?.startsWith('-')) {
      const split = takes.splits && words[k].match(takes.splits)
      if (split) {
        splitIn(split[1] || (words[k + 1] ?? ''), split[1] ? 1 : 2)
        continue
      }
      const option = words[k]
      k += optionWords(option, takes)
      if (option === '--') break
    }
    if (wrapper.endsWith('timeout')) limit = words[k]
    k += takes.operands ?? 0
    const shell = takes.shell && words[k]?.match(takes.shell)
    if (shell) return inText(shell[1] || words[k + 1])
  }
  // A line of assignments only (`DD=build/dd; …`) sets them for the commands after it.
  if (k >= words.length) Object.assign(vars, own)
  if (SHELLS.has(basename(words[k] ?? ''))) {
    const { script, text } = shellRuns(words, k)
    if (!script) return inText(text)
    words = Object.assign(script, { background: words.background })
    k = 0
  }
  if (k >= words.length) return []
  const program = { name: basename(words[k]), args: words.slice(k + 1), vars: own, background: words.background, limit }
  if (program.name === 'eval') return inText(program.args.join(' '))
  if (program.name === 'su') {
    const at = program.args.findIndex((arg) => arg === '-c' || arg === '--command')
    return at < 0 ? [program] : inText(program.args[at + 1])
  }
  if (program.name === 'find') return [program, ...executed(program.args).flatMap((command) => programsOf(command, own))]
  return [program, ...handedOver(program)]
}

/** The commands find's `-exec` and its kin run, each up to its `;` or `+`. */
const executed = (args) => args.flatMap((arg, at) => {
  if (!/^-(exec|ok)(dir)?$/.test(arg)) return []
  const command = args.slice(at + 1)
  const end = command.findIndex((word) => word === ';' || word === '+')
  return [end < 0 ? command : command.slice(0, end)]
})

/** The arguments `program` gives the repository's Python script `script` (`python3 -I tools/<script> …`), or null. */
const scriptArgs = ({ name, args }, script) => {
  if (name === script) return args
  if (!/^python[\d.]*$/.test(name)) return null
  const at = args.findIndex((arg) => !arg.startsWith('-'))
  return at >= 0 && basename(args[at]) === script ? args.slice(at + 1) : null
}

/** The programs run-long.py runs for `program`, in the background: shell text when it is one argument, else its words. */
const handedOver = (program) => {
  const args = scriptArgs(program, 'run-long.py')
  const at = args?.indexOf('--') ?? -1
  if (at < 0) return []
  const command = args.slice(at + 1)
  const inner = command.length === 1 ? programs(command[0], program.vars) : programsOf(command, program.vars)
  return inner.map((one) => ({ ...one, background: true }))
}

/** Why `command` would match its own shell, or null. */
export const selfMatching = (command) => {
  for (const { name, args } of programs(command)) {
    if (name !== 'pkill' && name !== 'pgrep') continue
    if (!args.some((arg) => /^(-[a-zA-Z]*f[a-zA-Z]*|--full)$/.test(arg))) continue
    // A bracketed letter (`[s]erve`) keeps the pattern from matching its own text.
    if (args.some((arg) => /\[[^\]]+\]/.test(arg))) continue
    // pgrep only reads; it is a problem once its PIDs go to kill.
    if (name === 'pgrep' && !/\bkill\b/.test(command)) continue
    return `\`${name} -f\` matches the full command line, so its pattern also matches the shell running this command.`
  }
  return null
}

const HOOKED = new Set(['commit', 'merge', 'cherry-pick', 'rebase', 'am', 'push'])
// git's own options before the subcommand that take the next word as their value.
const GIT_VALUE_OPTIONS = new Set(['-C', '-c', '--git-dir', '--work-tree', '--namespace', '--config-env'])
// The subcommands' options that take the next word as their value (a message can say `-n`).
const VALUE_OPTIONS = new Set(['-m', '-F', '-C', '-c', '-t', '--message', '--file', '--author', '--date', '--template', '--reuse-message', '--reedit-message', '--fixup', '--squash', '--trailer', '--cleanup', '--strategy', '--strategy-option'])

/** Whether git `commit`'s short-option cluster (`-an`, `-nm`, not `-uno`) holds `-n`. */
const commitClusterSkips = (cluster) => {
  for (const flag of cluster.slice(1)) {
    if (flag === 'n') return true
    // These take a value, attached or next: the rest of the cluster is that value.
    if ('mFCctuS'.includes(flag)) return false
  }
  return false
}

/** Why `command` skips the git hooks, or null. */
export const skipsHooks = (command) => {
  for (const { name, args } of programs(command)) {
    if (name !== 'git') continue
    let k = 0
    let hooksPath = false
    while (args[k]?.startsWith('-')) {
      if (GIT_VALUE_OPTIONS.has(args[k])) {
        hooksPath ||= /^core\.hookspath=/i.test(args[k + 1] ?? '')
        k++
      }
      k++
    }
    const subcommand = args[k]
    if (!HOOKED.has(subcommand)) continue
    if (hooksPath) return `\`git -c core.hooksPath=… ${subcommand}\` skips the git hooks' checks.`
    const rest = args.slice(k + 1)
    for (let j = 0; j < rest.length; j++) {
      const word = rest[j]
      if (word === '--') break
      if (VALUE_OPTIONS.has(word)) j++
      else if (word === '--no-verify' || (subcommand === 'commit' && /^-[a-zA-Z]/.test(word) && commitClusterSkips(word))) {
        return `\`git ${subcommand} --no-verify\` skips the git hooks' checks.`
      }
    }
  }
  return null
}

const XCODE_ACTIONS = new Set(['build', 'test', 'archive', 'analyze', 'install', 'installsrc', 'clean', 'docbuild', 'build-for-testing', 'test-without-building'])
// Flags that only print or export, building nothing.
const XCODE_QUERIES = new Set(['-showBuildSettings', '-showdestinations', '-showsdks', '-showTestPlans', '-list', '-version', '-help', '-usage', '-license', '-checkFirstLaunchStatus', '-runFirstLaunch', '-exportArchive', '-exportLocalizations', '-importLocalizations', '-downloadPlatform', '-downloadAllPlatforms'])

/** Whether xcodebuild's `args` build (an action, or a scheme/project/target, whose default action is build). */
const builds = (args) => !args.some((arg) => XCODE_QUERIES.has(arg))
  && args.some((arg) => XCODE_ACTIONS.has(arg) || /^-(scheme|project|workspace|target|derivedDataPath)$/.test(arg))

/** Whether a `-derivedDataPath` value is a checkout's or worktree's build/dd. */
const inBuildDd = (path, vars) => {
  const resolved = path
    .replace(/\$\{?([A-Za-z_]\w*)\}?/g, (whole, name) => (name === 'PWD' ? whole : vars[name] ?? whole))
    .replace(/^~(?=\/)/, homedir())
    .replace(/\/+$/, '')
  if (/^(\.\.?\/)*build\/dd$/.test(resolved)) return true
  if (/^(\$PWD|\$\{PWD\}|\$\(pwd\))\/(\.\.?\/)*build\/dd$/.test(resolved)) return true
  const root = resolved.match(/^(\/.*)\/build\/dd$/)?.[1]
  return Boolean(root) && existsSync(join(root, '.git'))
}

/** Why `command` builds an Apple target outside the shared cache or build/dd, or null. */
export const strayXcodeBuild = (command) => {
  for (const { name, args, vars } of programs(command)) {
    if ((name !== 'xcodebuild' && name !== 'xcodebuild.sh') || !builds(args)) continue
    if (name === 'xcodebuild') return '`xcodebuild` called directly skips the shared compile cache.'
    const at = args.indexOf('-derivedDataPath')
    if (at < 0) return '`tools/xcodebuild.sh` without `-derivedDataPath` builds into Xcode\'s DerivedData.'
    if (!inBuildDd(args[at + 1] ?? '', vars)) return `\`-derivedDataPath ${args[at + 1]}\` builds outside build/dd.`
  }
  return null
}

/** What stops Xcode or SwiftPM from checking, or confining, the code a package runs while it builds. Read by git grep's
 * -E too (tools/repo-lint.mjs), so no `\w` or `\s`. */
export const PACKAGE_CHECKS_OFF = 'skipPackagePluginValidation|skipMacroValidation|skipPackageSignatureValidation|IDESkip(PackagePlugin|Macro|PackageSignature)|IDEPackageSupportDisable[A-Za-z]*Sandbox|packageFingerprintPolicy[ =]+warn|swift (build|test|run|package) .*--disable-sandbox'
const CHECKS_OFF = new RegExp(PACKAGE_CHECKS_OFF)
/** Why `command` builds with a check on package code turned off, or null. */
export const skipsPackageChecks = (command) => {
  for (const { name, args } of programs(command)) {
    const off = ['xcodebuild', 'xcodebuild.sh', 'defaults', 'swift'].includes(name) && [name, ...args].join(' ').match(CHECKS_OFF)
    if (off) return `\`${off[0]}\` lets a package run code nobody reviewed.`
  }
  return null
}

/** Why `command` opens an iPhone simulator without a place for it (docs/guides/dev-app/idle-simulators.md#how-many-are-open-at-once), or null. */
export const bootsSimulator = (command, { env = process.env } = {}) => {
  const boots = programs(command).some(({ name, args: [action, ...args] }) => name === 'simctl' && (action === 'boot' || (action === 'bootstatus' && args.some((arg) => /^-[cd]*b/.test(arg)))))
  return boots && !env.CI ? 'This opens a simulator past the limit of how many are open at once here.' : null
}

/** What of Android a program starts, Gradle or an emulator, or null: asking its version or its list, or stopping it, starts nothing. */
const androidStartedBy = ({ name, args }) => {
  if (name === 'gradlew' && args.some((arg) => !/^(--?(stop|status|version|v|help|h))$/.test(arg))) return 'Gradle'
  if (name === 'emulator' && args.some((arg) => arg.startsWith('-avd') || arg.startsWith('@'))) return 'The Android emulator'
  return null
}
/** Why `command` would run Android on this computer, or null. */
export const androidHere = (command, { env = process.env } = {}) => {
  let exported
  for (const program of programs(command)) {
    if (program.name === 'export') exported = program.args.map((arg) => arg.match(ASSIGNMENT)).find((set) => set?.[1] === SWITCH)?.[2] ?? exported
    const started = androidStartedBy(program)
    if (!started) continue
    const own = program.vars[SWITCH] ?? exported
    const refusal = androidRefusal(started, own === undefined ? env : { ...env, [SWITCH]: own })
    if (refusal) return refusal.replace('tools/cloud-tests.mjs', tool('cloud-tests.mjs'))
  }
  return null
}

const SECONDS = { '': 1, s: 1, m: 60, h: 3600, d: 86400 }
/** The seconds a `sleep`'s arguments add up to (`30`, `1m`, `0.5h`). */
const sleepSeconds = (args) => args.reduce((sum, arg) => {
  const m = arg.match(/^(\d+(?:\.\d+)?|\.\d+)([smhd]?)$/)
  return m ? sum + Number(m[1]) * SECONDS[m[2]] : sum
}, 0)

/** Why `command` polls CI or waits on time, or null. `background`: the Bash tool's run_in_background. */
export const pollsCi = (command, { background = false } = {}) => {
  for (const { name, args, background: own } of programs(command)) {
    if (name === 'sleep' && !background && !own && sleepSeconds(args) >= 30) {
      return `A foreground \`sleep ${args.join(' ')}\` waits on time and wakes you for nothing new.`
    }
    if (name !== 'gh') continue
    if (args[0] === 'pr' && args[1] === 'checks' && args.includes('--watch')) {
      return '`gh pr checks --watch` reprints the whole check table every 10 s into this turn and knows nothing of the reviewers.'
    }
    if (args[0] === 'run' && args[1] === 'watch') return '`gh run watch` streams a run\'s progress into this turn.'
    if (args[0] === 'event' && args[1] === 'listen') {
      return '`gh event listen` on its own wakes you on every event and never on a reply, a resolved thread or a Greptile score edit.'
    }
  }
  return null
}

// The longest one foreground call may hold the agent, in seconds: tools/pr-gate.py's BUDGET and tools/run-long.py's WAIT.
const LONGEST_WAIT = 240
// What the Bash tool's timeout needs beyond that wait, for the last check and the logs, and what it is when not given (ms).
const CHECK_ROOM = 60_000
const BASH_TIMEOUT = 120_000

/** The seconds a call of one of the two waiting scripts holds the agent at most, or null for any other program. */
const boundedWait = (program) => {
  const gate = scriptArgs(program, 'pr-gate.py')
  if (gate && !gate.includes('--watch')) return null
  const args = gate ?? scriptArgs(program, 'run-long.py')
  if (!args) return null
  const own = args.includes('--') ? args.slice(0, args.indexOf('--')) : args
  // `--flag 9` or `--flag=9`, else `fallback`.
  const seconds = (flag, fallback) => {
    const at = own.findIndex((arg) => arg === flag || arg.startsWith(`${flag}=`))
    if (at < 0) return fallback
    return Number(own[at] === flag ? own[at + 1] : own[at].slice(flag.length + 1))
  }
  return Math.min(seconds('--budget', LONGEST_WAIT), seconds('--hold', Infinity))
}

/** Why `command` could hold the agent past LONGEST_WAIT, or be cut off in a wait of its own, or null. `background`: the
 * Bash tool's run_in_background; `timeout`: its timeout in milliseconds. */
export const holdsTooLong = (command, { background = false, timeout } = {}) => {
  // run-long.py is for macOS and Linux only.
  if (background || process.platform === 'win32') return null
  const given = timeout ?? BASH_TIMEOUT
  const foreground = programs(command).filter((program) => !program.background)
  const waits = foreground.map(boundedWait).filter((seconds) => seconds !== null)
  if (waits.length) {
    const longest = Math.max(...waits)
    if (longest > LONGEST_WAIT) return `\`--budget ${longest}\` in the foreground waits longer than the ${LONGEST_WAIT} s a prompt cache allows.`
    return longest * 1000 + CHECK_ROOM <= given ? null
      : `This waits up to ${longest} s, so the Bash tool's timeout (${given / 1000} s) would cut it off before its answer: give it 300000 and run the same command again.`
  }
  for (const { limit = '' } of foreground) {
    const seconds = sleepSeconds([limit])
    if (seconds > LONGEST_WAIT) return `A foreground \`timeout ${seconds}\` may hold this turn for ${Math.round(seconds / 60)} minutes, and past 4 the prompt cache is gone: your whole context is written again.`
  }
  if (given > LONGEST_WAIT * 1000) {
    return `A foreground call with a ${given / 1000} s timeout may hold this turn for longer than 4 minutes, and past that the prompt cache is gone: your whole context is written again. Give it 240000 at most when it is shorter than that.`
  }
  return null
}

const desktopStop = (command) => {
  if (!/codync/i.test(command)) return null
  for (const { name, args } of programs(command)) {
    if (name !== 'pkill' && name !== 'killall' && !(name === 'pgrep' && /\bkill\b/.test(command))) continue
    for (const arg of args) {
      const app = arg.replace(/^\^|\$$/g, '')
      if (/^Codync( Dev)?$/i.test(app)) {
        const bundle = app.toLowerCase() === 'codync' ? 'Codync' : 'Codync Dev'
        return `Stopping by name also stops simulators. For the installed desktop only, run ${tool('stop-desktop.sh')} "/Applications/${bundle}.app".`
      }
    }
  }
  return null
}

const shellSyntax = (command) => {
  if (!/['"]/.test(command) && !command.includes('${(f)')) return null
  const syntax = {}
  parse(command, syntax)
  if (syntax.zsh) return 'Replace zsh line splitting with a Bash pipeline such as while IFS= read -r f; do echo "$f"; done.'
  // Require both parsers to agree. Bash 3.2 misreads literal quotes in heredocs and comments
  // inside substitutions. Our substitution scanner skips heredocs but also sees comment text.
  if (syntax.unpaired && !(command.includes('$(') && /\s#/.test(command)) && existsSync('/bin/bash')) {
    const { stderr } = spawnSync('/bin/bash', ['--noprofile', '--norc', '-n'], {
      input: command, encoding: 'utf8', env: { LC_ALL: 'C' }, timeout: 1000,
    })
    if (/unexpected EOF while looking for matching/.test(stderr)) return 'Pair the quotes and command substitutions in this Bash command.'
  }
  return null
}

/** A simulator's udid, as a word of its own: the path of a task's worktree has such ids in it. */
const UDID = /(?<![\w./-])[0-9A-F]{8}-([0-9A-F]{4}-){3}[0-9A-F]{12}(?![\w./-])/i
/** What simctl can only do with a simulator that is open. */
const ASKS_SIMULATOR = new Set(['addmedia', 'get_app_container', 'getenv', 'install', 'io', 'keychain', 'launch', 'listapps', 'location', 'openurl', 'pbcopy', 'pbpaste', 'pbsync', 'privacy', 'push', 'spawn', 'status_bar', 'terminate', 'ui', 'uninstall'])
/** What opens one: the command line may go on to use it. */
const OPENS_SIMULATOR = /ios-simulator\.mjs|maestro-run\.mjs|phone-account/

/** The checkout `folder` is in, or null. */
const checkoutOf = (folder) => {
  if (existsSync(join(folder, '.git'))) return folder
  return dirname(folder) === folder ? null : checkoutOf(dirname(folder))
}

/** Notes that `command` uses the simulators it asks something of; why it can't, or null. `cwd`: where it runs. */
const simulatorShutDown = async (command, cwd) => {
  const simctl = /\bsimctl\b/.test(command)
  if (!simctl && !UDID.test(command)) return null
  const { PREFIX, usedByHand } = await import('../open-simulators.mjs')
  const { sandboxName } = await import('../../apps/desktop/src/shared/dev-sandbox.ts')
  // One it doesn't name, as in `simctl io "$SIM" …`, is its checkout's own. Not when it names another, by a udid that isn't
  // a worktree's. `booted` may be its own too, but never one that was shut down.
  const own = simctl && !UDID.test(command) ? PREFIX + sandboxName(basename(checkoutOf(cwd) ?? ROOT)) : null
  const shut = usedByHand(command, own, tool('ios-simulator.mjs'))
  if (!shut || OPENS_SIMULATOR.test(command)) return null
  const needsIt = programs(command).some(({ name, args }) => name === 'simctl' && ASKS_SIMULATOR.has(args[0]) && !args.includes('booted'))
  return needsIt ? `${shut.why} ${shut.how}` : null
}

const CHECKS = [[desktopStop, 'Use a sandbox PID for a test build.'], [shellSyntax, 'Keep the same action and permissions.'], [selfMatching, PKILL_FIX], [skipsHooks, NO_VERIFY_FIX], [skipsPackageChecks, TRUST_FIX], [strayXcodeBuild, XCODEBUILD_FIX], [bootsSimulator, BOOT_FIX], [androidHere, 'This computer tests its own app: a Mac the iPhone and the macOS app, Linux and Windows theirs.'], [pollsCi, WAIT_FIX], [holdsTooLong, LONG_FIX]]

const refuse = (message) => {
  process.stderr.write(`${message}\n`)
  process.exit(2)
}

const main = async () => {
  let input
  try {
    input = JSON.parse(readFileSync(0, 'utf8'))
  } catch {
    return
  }
  const command = input?.tool_input?.command
  if (typeof command !== 'string') return
  const background = input.tool_input.run_in_background === true
  for (const [check, fix] of CHECKS) {
    const why = check(command, { background, timeout: input.tool_input.timeout })
    if (why) refuse(`${why} ${fix}`)
  }
  const shut = await simulatorShutDown(command, input.cwd ?? process.cwd())
  if (shut) refuse(shut)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main()
