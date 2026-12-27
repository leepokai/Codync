#!/usr/bin/env node
// Picks each item's review tier for the review-issue-pr workflow from GitHub's metadata alone (state, head, changed
// paths and line counts): no agent judgement, and nothing from the item is checked out or run.
// Rules: docs/guides/issue-pr-review.md#tiers. Usage:
//   node tools/review-issue-pr/plan.mjs --items "pr 748, issue 763"
import { execFileSync } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { classify } from '../after-code-change/plan.mjs'

// Lite: a small change in one area. Counted without tests and docs, which add no behavior.
export const LITE_CODE_LINES = 150
export const LITE_TOTAL_LINES = 300
export const LITE_FILES = 6
// Past this a PR is excessive (docs/guides/issue-pr-review/tiers-and-outcomes.md "Routine or excessive"): the full tier.
export const FULL_CODE_LINES = 400
export const FULL_TOTAL_LINES = 1000

// Paths that steer agents, or run on CI, on commit, or while building: the same patterns as tools/pr-security-scan.py's
// STEERS_AGENTS and RUNS_CODE, which plan-test.mjs checks they stay.
export const STEERS_AGENTS = new RegExp(String.raw`(^|/)(CLAUDE\.md|AGENTS\.md|SKILL\.md|REVIEW\.md|greptile\.json|\.mcp\.json)$|(^|/)\.(claude|agents|codex|cursor|greptile)/|^\.github/copilot|^\.github/triagers\.json$`)
export const RUNS_CODE = new RegExp(String.raw`^\.github/|^\.githooks/|(^|/)tools/|(^|/)package(-lock)?\.json$|(^|/)Cargo\.(toml|lock)$|` +
  String.raw`(^|/)[^/]+\.gradle(\.kts)?$|(^|/)gradle(-wrapper)?\.properties$|(^|/)libs\.versions\.toml$|(^|/)rust-toolchain(\.toml)?$|` +
  String.raw`(^|/)\.cargo/|(^|/)\.npmrc$|(^|/)wrangler\.(toml|jsonc?)$|(^|/)[^/]+\.config\.[cm]?[jt]s$|` +
  String.raw`(^|/)Package\.(swift|resolved)$|project\.yml$|\.(sh|ps1|bat|cmd)$|^\.gitleaks\.toml$|^\.semgrepignore$|` +
  String.raw`(^|/)build\.rs$|(^|/)buildSrc/|(^|/)gradlew$|(^|/)gradle/wrapper/|(^|/)binding\.gyp$|` +
  String.raw`(^|/)(yarn\.lock|\.yarnrc(\.yml)?|pnpm-lock\.yaml|pnpm-workspace\.yaml|\.pnpmfile\.cjs|bun\.lockb?|bunfig\.toml|npm-shrinkwrap\.json)$|^host/vendor/|^packaging/|\.xcodeproj/|\.xcworkspace/|` +
  String.raw`(^|/)Makefile$|\.mk$|(^|/)\.git(attributes|modules)$|(^|/)\.(husky|devcontainer|vscode)/|(^|/)lefthook[^/]*$|` +
  String.raw`(^|/)\.envrc$|(^|/)\.pre-commit-config\.yaml$|(^|/)electron-builder[^/]*$`)
// Either list, any case: what tools/pr-outside-files.py blocks for an outside author.
const OUTSIDE_BLOCKED = new RegExp(`${STEERS_AGENTS.source}|${RUNS_CODE.source}`, 'i')
// Trust boundaries (docs/guides/security-check.md): device permissions, approvals, pairing, the vault, keys and
// tokens, accounts and logins, crypto, signing, the relay, the cloud and the network between computers; a word in
// any folder or file name counts.
const TRUST = /^(cloud|relay|private-relay|discord)\/|^host\/src\/(remote|vault)\/|^host\/crates\/network\/|(^|\/)[^/]*(device|vault|pair|crypto|approval|permission|auth|token|keychain|signing|secret|oauth|login|account|credential|(?<![a-z])key(s|store)?(?![a-z]))[^/]*(\/|$)/i
// Tests add no behavior, nor do the end-to-end specs and flows: none of them count toward the size. Only a unit test
// (hasTest) proves a problem without an app run.
const isUnitTest = (path) => classify(path).area === 'unit-tests'
const isTest = (path) => isUnitTest(path) || classify(path).area === 'desktop-e2e' || /^apps\/maestro\//.test(path)
// after-code-change counts the website as inert (it ships on its own), but its code is code someone else wrote.
const isCode = (path) => !isTest(path) && (!classify(path).inert || (/^web\//.test(path) && !/\.mdx?$/.test(path)))
// Item paths are named in the reasons only when they are plain, so no text from the item reaches an agent.
const plain = (path) => /^[A-Za-z0-9._/-]{1,120}$/.test(path)

/** Why a PR's paths need the full tier, if they do. */
const fullBy = (paths) => {
  const why = []
  const add = (test, what) => {
    const hits = paths.filter(test)
    if (!hits.length) return
    const shown = hits.filter(plain).slice(0, 3)
    const more = hits.length - shown.length
    why.push(`${what} (${[...shown, ...(more ? [`${more} more`] : [])].join(', ')})`)
  }
  add((p) => !plain(p), 'paths with unusual characters')
  add((p) => STEERS_AGENTS.test(p), 'agent instructions')
  add((p) => RUNS_CODE.test(p), 'CI, hooks, dependencies or build tooling')
  add((p) => TRUST.test(p), 'a trust boundary')
  add((p) => Boolean(classify(p).full), 'packaging, platform code or the wire (the after-code-change full tier)')
  return why
}

// What each tier runs: one security reader or two, and the lowest after-code-change tier (none: its own plan picks it).
const SHAPE = {
  lite: { security: 'single', afterCodeChangeAtLeast: 'none' },
  standard: { security: 'two', afterCodeChangeAtLeast: 'standard' },
  full: { security: 'two', afterCodeChangeAtLeast: 'standard' },
}
const shaped = (base, tier, reasons) => ({ steersAgents: false, ...base, tier, ...SHAPE[tier], reasons })

/**
 * One item's plan. `meta`: for a PR {state, isDraft, headRefOid, files: [{path, additions, deletions}], additions, deletions, changedFiles}, for an issue
 * {state, closedByPullRequestsReferences: [{number, state}]}. Pure, so tests feed it canned input.
 */
export const planItem = (kind, number, meta) => {
  const item = { kind, number }
  // A skipped item is never read, so it steers nothing; the workflow's schema wants the field on every item.
  const skipped = (skip) => ({ ...item, skip, steersAgents: false, reasons: [] })
  if (meta.state !== 'OPEN') return skipped(`${kind} is ${String(meta.state).toLowerCase()}`)
  if (kind === 'issue') {
    const linked = (meta.closedByPullRequestsReferences ?? []).map((p) => `#${Number(p.number)} (${String(p.state).toLowerCase()})`)
    return shaped({ ...item, linked }, 'lite',
      ['issue: its text is checked by one lens, and its fix is our own code, so after-code-change runs at the tier its diff picks'])
  }
  if (meta.isDraft) return skipped('pr is a draft: not ready for review')
  const files = meta.files ?? []
  const paths = files.map((f) => f.path)
  const lines = (f) => (f.additions ?? 0) + (f.deletions ?? 0)
  // GitHub lists at most 100 files; the PR's own totals count them all.
  const total = Math.max(files.reduce((n, f) => n + lines(f), 0), (meta.additions ?? 0) + (meta.deletions ?? 0))
  const code = files.filter((f) => isCode(f.path))
  const codeLines = code.reduce((n, f) => n + lines(f), 0)
  const areas = [...new Set(code.map((f) => classify(f.path).area))]
  const hasTest = paths.some(isUnitTest)
  const size = `${files.length} files, ${total} changed lines (${codeLines} outside tests and docs), areas ${areas.join(', ') || 'none'}`
  const why = fullBy(paths)
  if (codeLines > FULL_CODE_LINES || total > FULL_TOTAL_LINES) why.push(`large: ${size}`)
  if ((meta.changedFiles ?? 0) > files.length) why.push(`${meta.changedFiles} files, more than GitHub lists`)
  // Paths GitHub didn't list could be anything, so they count.
  const steersAgents = paths.some((p) => STEERS_AGENTS.test(p)) || (meta.changedFiles ?? 0) > files.length
  // What CI's outside-files check (tools/pr-outside-files.py) fails an outside PR on; a package.json there is read key by
  // key, so only CI can say, and its plain paths alone are named (no text from the item reaches an agent).
  const outsideBlocked = paths.filter((p) => plain(p) && !/(^|\/)package\.json$/i.test(p) && OUTSIDE_BLOCKED.test(p))
  const base = { ...item, head_sha: meta.headRefOid, size, hasTest, steersAgents, outsideBlocked }
  if (why.length) return shaped(base, 'full', why.map((w) => `full: ${w}`))
  if (codeLines <= LITE_CODE_LINES && total <= LITE_TOTAL_LINES && files.length <= LITE_FILES && areas.length <= 1) {
    return shaped(base, 'lite', [`lite: ${size}`])
  }
  return shaped(base, 'standard', [`standard: ${size}`])
}

/** "pr 748, issue 763" → [{kind, number}]. */
export const parseItems = (s) => [...String(s).matchAll(/\b(issue|pr)\s*#?(\d+)/gi)].map((m) => ({ kind: m[1].toLowerCase(), number: Number(m[2]) }))

const gh = (...a) => JSON.parse(execFileSync('gh', a, { encoding: 'utf8', maxBuffer: 64 << 20 }))
const FIELDS = { pr: 'state,isDraft,headRefOid,files,additions,deletions,changedFiles', issue: 'state,closedByPullRequestsReferences' }
const fetchMeta = ({ kind, number }) => gh(kind, 'view', String(number), '--json', FIELDS[kind])

const cli = () => {
  const args = process.argv.slice(2)
  if (args.length !== 2 || args[0] !== '--items') throw new Error('usage: plan.mjs --items "pr 748, issue 763"')
  const items = parseItems(args[1])
  if (!items.length) throw new Error('--items names each item with its kind: "pr 748, issue 763"')
  console.log(JSON.stringify({ items: items.map((it) => planItem(it.kind, it.number, fetchMeta(it))) }, null, 2))
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) cli()
