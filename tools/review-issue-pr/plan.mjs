#!/usr/bin/env node
// Picks each item's review tier for the review-issue-pr workflow from GitHub's metadata alone (state, head, changed
// paths and line counts): no agent judgement, and nothing from the item is checked out or run.
// Rules: docs/guides/issue-pr-review.md#tiers. Usage:
//   node tools/review-issue-pr/plan.mjs --items "pr 748, issue 763"
import { execFileSync } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { classify } from '../after-change/plan.mjs'

export const TIERS = ['lite', 'standard', 'full']
// Lite: a small change in one area. Counted without tests and docs, which add no behavior.
export const LITE_CODE_LINES = 150
export const LITE_TOTAL_LINES = 300
export const LITE_FILES = 6
// Past this a PR is excessive (docs/guides/issue-pr-review.md "Routine or excessive"): the full tier.
export const FULL_CODE_LINES = 400
export const FULL_TOTAL_LINES = 1000

// Paths that steer agents, or run on CI, on commit, or while building (tools/pr-security-scan.py's STEERS_AGENTS and RUNS_CODE).
const STEERS_AGENTS = /(^|\/)(CLAUDE\.md|AGENTS\.md|SKILL\.md)$|(^|\/)\.(claude|agents|cursor)\/|^\.github\/copilot/
const RUNS_CODE = /^\.github\/|^\.githooks\/|(^|\/)tools\/|(^|\/)package(-lock)?\.json$|(^|\/)Cargo\.(toml|lock)$|(^|\/)build\.gradle(\.kts)?$|(^|\/)settings\.gradle(\.kts)?$|(^|\/)Package\.(swift|resolved)$|project\.yml$|\.(sh|ps1)$/
// Trust boundaries (docs/guides/security-check.md): device permissions, approvals, pairing, the vault, keys and
// tokens, crypto, signing, the relay, the cloud and the network between computers.
const TRUST = /^(cloud|relay|private-relay|discord)\/|^host\/src\/(remote|vault)\/|^host\/crates\/network\/|(^|\/)[^/]*(device|vault|pair|crypto|approval|permission|auth|token|keychain|signing|secret)[^/]*$/i
// Tests add no behavior: they don't count toward the size, and a PR that brings one can show its fix with it.
const isTest = (path) => ['unit-tests', 'desktop-e2e'].includes(classify(path).area) || /^apps\/maestro\//.test(path)

/** Why a PR's paths need the full tier, if they do. */
const fullBy = (paths) => {
  const why = []
  const first = (test) => paths.filter(test).slice(0, 3).join(', ')
  const add = (test, what) => { const hit = first(test); if (hit) why.push(`${what} (${hit})`) }
  add((p) => STEERS_AGENTS.test(p), 'agent instructions')
  add((p) => RUNS_CODE.test(p), 'CI, hooks, dependencies or build tooling')
  add((p) => TRUST.test(p), 'a trust boundary')
  add((p) => Boolean(classify(p).full), 'packaging, platform code or the wire (the after-change full tier)')
  return why
}

/**
 * One item's plan. `meta`: for a PR {state, isDraft, headRefOid, files: [{path, additions, deletions}], additions, deletions, changedFiles}, for an issue
 * {state, closedByPullRequestsReferences: [{number, state}]}. Pure, so tests feed it canned input.
 */
export const planItem = (kind, number, meta) => {
  const item = { kind, number }
  if (meta.state !== 'OPEN') return { ...item, skip: `${kind} is ${String(meta.state).toLowerCase()}`, reasons: [] }
  if (kind === 'issue') {
    const linked = (meta.closedByPullRequestsReferences ?? []).map((p) => `#${p.number} (${String(p.state).toLowerCase()})`)
    return {
      ...item,
      tier: 'lite',
      security: 'single',
      confirm: 'auto',
      afterChangeAtLeast: 'none',
      linked,
      reasons: ['issue: its text is checked by one lens, and its fix is our own code, so after-change runs at the tier its diff picks'],
    }
  }
  if (meta.isDraft) return { ...item, skip: 'pr is a draft: not ready for review', reasons: [] }
  const files = meta.files ?? []
  const paths = files.map((f) => f.path)
  const lines = (f) => (f.additions ?? 0) + (f.deletions ?? 0)
  // GitHub lists at most 100 files; the PR's own totals count them all.
  const total = Math.max(files.reduce((n, f) => n + lines(f), 0), (meta.additions ?? 0) + (meta.deletions ?? 0))
  const code = files.filter((f) => !isTest(f.path) && !classify(f.path).inert)
  const codeLines = code.reduce((n, f) => n + lines(f), 0)
  const areas = [...new Set(code.map((f) => classify(f.path).area))]
  const hasTest = paths.some(isTest)
  const size = `${files.length} files, ${total} changed lines (${codeLines} outside tests and docs), areas ${areas.join(', ') || 'none'}`
  const why = fullBy(paths)
  if (codeLines > FULL_CODE_LINES || total > FULL_TOTAL_LINES) why.push(`large: ${size}`)
  if ((meta.changedFiles ?? 0) > files.length) why.push(`${meta.changedFiles} files, more than GitHub lists`)
  const base = { ...item, head_sha: meta.headRefOid, size, hasTest }
  if (why.length) {
    return { ...base, tier: 'full', security: 'two', confirm: 'auto', afterChangeAtLeast: 'standard', reasons: why.map((w) => `full: ${w}`) }
  }
  if (codeLines <= LITE_CODE_LINES && total <= LITE_TOTAL_LINES && files.length <= LITE_FILES && areas.length <= 1) {
    return {
      ...base,
      tier: 'lite',
      security: 'single',
      confirm: hasTest ? 'test' : 'auto',
      afterChangeAtLeast: 'none',
      reasons: [`lite: ${size}${hasTest ? '; it brings a test, which shows the fix without an app run' : ''}`],
    }
  }
  return { ...base, tier: 'standard', security: 'two', confirm: 'auto', afterChangeAtLeast: 'standard', reasons: [`standard: ${size}`] }
}

/** "pr 748, issue 763" → [{kind, number}]. */
export const parseItems = (s) => [...String(s).matchAll(/\b(issue|pr)\s*#?(\d+)/gi)].map((m) => ({ kind: m[1].toLowerCase(), number: Number(m[2]) }))

const gh = (...a) => JSON.parse(execFileSync('gh', a, { encoding: 'utf8', maxBuffer: 64 << 20 }))
const FIELDS = { pr: 'state,isDraft,headRefOid,files,additions,deletions,changedFiles', issue: 'state,closedByPullRequestsReferences' }
export const fetchMeta = ({ kind, number }) => gh(kind, 'view', String(number), '--json', FIELDS[kind])

const cli = () => {
  const args = process.argv.slice(2)
  if (args.length !== 2 || args[0] !== '--items') throw new Error('usage: plan.mjs --items "pr 748, issue 763"')
  const items = parseItems(args[1])
  if (!items.length) throw new Error('--items names each item with its kind: "pr 748, issue 763"')
  console.log(JSON.stringify({ items: items.map((it) => planItem(it.kind, it.number, fetchMeta(it))) }, null, 2))
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) cli()
