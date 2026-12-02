#!/usr/bin/env node
// Claude Code PreToolUse hook for Bash (.claude/settings.json): refuses a command that stops processes by a full
// command-line pattern. `pkill -f "serve --port 19398"` also matches the shell running it (its own command line holds
// the pattern), kills that shell and leaves the tool call hanging: once for 7.7 hours. Exit 2 shows the message to
// the agent, which then uses the fix it names.
import { readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const FIX = 'Stop it by port or PID instead: `node tools/stop-port.mjs <port>` (or `--sandbox` for this worktree\'s `npm run dev`), `kill <pid>` of a process you started, or `pkill -x <exact process name>`. If a pattern is unavoidable, bracket its first letter so it cannot match your own shell: `pkill -f "[s]erve --port 19398"`.'

/** Why `command` would match its own shell, or null. */
export const selfMatching = (command) => {
  // Only where a command starts (the line's start, after `;`, `&&`, `||`, `|` or `$(`, maybe behind sudo or env):
  // a commit message or an echo that only mentions pkill runs nothing.
  for (const m of command.matchAll(/(?:^|[;&|\n]|\$\()\s*(?:(?:sudo|env|command)\s+(?:-\S+\s+)*)?(pkill|pgrep)\b([^|;&\n)]*)/g)) {
    const [, tool, rest] = m
    if (!/(^|\s)(-[a-zA-Z]*f[a-zA-Z]*|--full)(\s|$)/.test(rest)) continue
    // A bracketed letter (`[s]erve`) keeps the pattern from matching its own text.
    if (/\[[^\]]+\]/.test(rest)) continue
    // pgrep only reads; it is a problem once its PIDs go to kill.
    if (tool === 'pgrep' && !/\bkill\b/.test(command)) continue
    return `\`${tool} -f\` matches the full command line, so its pattern also matches the shell running this command.`
  }
  return null
}

const main = () => {
  let input
  try {
    input = JSON.parse(readFileSync(0, 'utf8'))
  } catch {
    return
  }
  const command = input?.tool_input?.command
  if (typeof command !== 'string') return
  const why = selfMatching(command)
  if (why) {
    process.stderr.write(`${why} ${FIX}\n`)
    process.exit(2)
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
