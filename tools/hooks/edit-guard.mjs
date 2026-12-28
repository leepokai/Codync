#!/usr/bin/env node
// Claude Code PreToolUse hook for file edits (.claude/settings.json): refuses edits to generated files, naming their
// source. Exit 2 shows the message to the agent.
import { readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const GENERATED = [
  [/\.xcodeproj\/project\.pbxproj$/, 'apps/Codync.xcodeproj is generated: edit apps/project.yml, then run `xcodegen generate --spec apps/project.yml`.'],
]

/** Why `path` must not be edited by hand, or null. */
export const generatedFile = (path) => GENERATED.find(([pattern]) => pattern.test(path))?.[1] ?? null

const main = () => {
  let input
  try {
    input = JSON.parse(readFileSync(0, 'utf8'))
  } catch {
    return
  }
  const path = input?.tool_input?.file_path ?? input?.tool_input?.notebook_path
  if (typeof path !== 'string') return
  const why = generatedFile(path)
  if (why) {
    process.stderr.write(`${why}\n`)
    process.exit(2)
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
