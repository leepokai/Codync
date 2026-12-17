// Invites the people our merged pull request credits as co-authors (docs/guides/issue-pr-review.md#our-own-version)
// to the Codync Discord with the Contributor role, the first time they are credited: the comment is the one
// .github/workflows/contributor.yml posts on a first merged pull request. Run by that workflow from the default
// branch, never with the pull request's code:
//
//   node tools/contributor-invite.mjs <pr number> [--dry-run]     (GH_TOKEN, REPO=owner/name; run in a full clone)
//
// The commit messages are data: only the numeric id of GitHub's noreply address is read from them (coauthors.ts),
// and the login comes from GitHub's account for that id. Prints one count per outcome, never who.
import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { coAuthorIds } from '../discord/src/coauthors.ts'

const run = (cmd) => (args) => execFileSync(cmd, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 64 << 20 })

export const message = (login) =>
  `Thanks for your first merged contribution, @${login}! Join the Codync Discord with the **Contributor** role in one step: https://discord.codync.dev`

/** GitHub's account for a user id, or null when there's none. */
function account(gh, id) {
  try {
    return JSON.parse(gh(['api', `user/${id}`]))
  } catch (e) {
    if (/HTTP 404/.test(e.stderr ?? '')) return null
    throw e
  }
}

/** Invites the co-authors of pull request `pr`; returns the count of each outcome and the logins it (would have) invited. */
export function invite(pr, { repo, gh = run('gh'), git = run('git'), dryRun = false }) {
  const owner = repo.split('/')[0]
  const pull = JSON.parse(gh(['api', `repos/${repo}/pulls/${pr}`]))
  if (!pull.merged_at || pull.base.ref !== 'dev' || pull.user.login !== owner || pull.head.repo?.full_name !== repo) {
    return { counts: { not_ours: 1 }, invited: [] }
  }
  const commits = gh(['api', '--paginate', `repos/${repo}/pulls/${pr}/commits`, '--jq', '.[] | [.sha, .commit.message] | @json'])
    .split('\n').filter(Boolean).map((line) => JSON.parse(line))
  // A squash merge writes the credit into its own commit only.
  commits.push([pull.merge_commit_sha, git(['log', '-1', '--format=%B', pull.merge_commit_sha])])
  const own = new Set(commits.map(([sha]) => sha))
  // Invited by an earlier run on this pull request (one that partly failed, or a second dispatch).
  const posted = new Set(gh(['api', '--paginate', `repos/${repo}/issues/${pr}/comments`, '--jq', '.[] | select(.user.login == "github-actions[bot]") | .body | @json'])
    .split('\n').filter(Boolean).map((line) => JSON.parse(line)))
  const counts = {}
  const invited = []
  const count = (outcome) => { counts[outcome] = (counts[outcome] ?? 0) + 1 }

  for (const id of coAuthorIds(commits.map(([, body]) => body).join('\n'))) {
    try {
      const user = account(gh, id)
      if (!user) { count('unknown_account'); continue }
      if (user.login === owner) { count('maintainer'); continue }
      if (user.type !== 'User') { count('bot'); continue }
      // Credited before in a commit on dev, other than this pull request's own: invited then. NUL (-z) is the one
      // byte a commit message can't hold.
      const earlier = git(['log', '-z', '--format=%H%n%B', '--fixed-strings', `--grep=<${id}+`, pull.merge_commit_sha])
        .split('\0').some((entry) => !own.has(entry.split('\n', 1)[0]) && coAuthorIds(entry).includes(id))
      const invitedBefore = posted.has(message(user.login)) || earlier || Number(gh(['pr', 'list', '--repo', repo, '--author', user.login, '--state', 'merged', '--limit', '1', '--json', 'number', '--jq', 'length'])) > 0
      if (invitedBefore) { count('already_invited'); continue }
      if (!dryRun) gh(['api', `repos/${repo}/issues/${pr}/comments`, '-f', `body=${message(user.login)}`])
      invited.push(user.login)
      count('invited')
    } catch (e) {
      console.error(`co-author ${id}: ${(e.stderr || e.message).trim()}`)
      count('failed')
    }
  }
  return { counts, invited }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const pr = process.argv[2]
  const dryRun = process.argv.includes('--dry-run')
  if (!/^\d+$/.test(pr ?? '') || !process.env.REPO) {
    console.error('usage: REPO=owner/name node tools/contributor-invite.mjs <pr number> [--dry-run]')
    process.exit(2)
  }
  const { counts, invited } = invite(pr, { repo: process.env.REPO, dryRun })
  const line = Object.entries(counts).map(([k, v]) => `${k}=${v}`).join(' ') || 'no co-authors'
  const title = `Co-author invites for #${pr}${dryRun ? ' (dry run)' : ''}`
  console.log(`::notice title=${title}::${line}`)
  if (dryRun) for (const login of invited) console.log(`would invite @${login}`)
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${title}: ${line}\n`)
  if (counts.failed) process.exit(1)
}
