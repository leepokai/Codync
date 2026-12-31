#!/usr/bin/env node
// Puts what the picture comparisons found on the pull request: one comment, brought up to date on every push, and none
// while no screen has changed (.github/workflows/ui-screenshots.yml). A platform's report comes in as `<PLATFORM>_REPORT`,
// run.mjs's output, and the address of its page as `<PLATFORM>_PAGE`. All of it comes from jobs that ran the
// branch's own code, so it is data: names are reduced to plain words, the address must be one of this repository's
// artifacts, and nothing of it is run. Needs GH_TOKEN, REPO and NUMBER, and no package.
import { execFileSync } from 'node:child_process'
import { ciPlatforms, different, marked, marker, markdown } from './report.mjs'

const { REPO, NUMBER } = process.env
const gh = (args, body) => execFileSync('gh', ['api', ...args, ...(body ? ['--input', '-'] : [])], { encoding: 'utf8', maxBuffer: 1 << 26, input: body && JSON.stringify({ body }) })

const GUIDE = 'https://github.com/leepokai/Codync/blob/dev/docs/guides/ui-screenshots.md'
/** What is said of each platform: the digest a reason must name (none while no screen changed), and the words. */
const parts = Object.keys(ciPlatforms).flatMap((platform) => {
  const [json, page] = ['REPORT', 'PAGE'].map((what) => process.env[`${platform.toUpperCase()}_${what}`])
  if (!json) return []
  const report = { ...JSON.parse(json), platform }
  const { digest } = report
  if (!/^[0-9a-f]{12}$/.test(digest)) throw new Error(`${platform}: no digest`)
  if (!new RegExp(`^https://github\\.com/${REPO}/actions/runs/\\d+/artifacts/\\d+$`).test(page)) throw new Error(`${platform}: the page is no artifact of ${REPO}`)
  return [{ platform, digest: different(report) && digest, text: markdown(report, page) }]
})
const open = parts.filter(({ digest }) => digest)
const comments = JSON.parse(gh(['--paginate', '--slurp', `repos/${REPO}/issues/${NUMBER}/comments?per_page=100`])).flat()
const mine = comments.find((c) => c.user.login === 'github-actions[bot]' && marked(c.body))
const body = [
  marker(open),
  ...(parts.length ? parts.map(({ text }) => text) : ['No screen changed.', '']),
  `A difference fails nothing. Whoever runs this pull request says which ones are meant ([how](${GUIDE})).`,
].join('\n')
if (mine) {
  if (mine.body !== body) gh(['--method', 'PATCH', `repos/${REPO}/issues/comments/${mine.id}`], body)
} else if (open.length) {
  gh(['--method', 'POST', `repos/${REPO}/issues/${NUMBER}/comments`], body)
}
