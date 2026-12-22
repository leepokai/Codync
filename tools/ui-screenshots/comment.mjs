#!/usr/bin/env node
// Puts what the picture comparisons found on the pull request: one comment, brought up to date on every push, and none
// while no screen has changed (.github/workflows/ui-screenshots.yml). A platform's report comes in as `<PLATFORM>_REPORT`,
// run.mjs's output, and the address of its page as `<PLATFORM>_PAGE`. The branch's own code made the report, so it is
// data: names are reduced to plain words, and nothing of it is run. Needs GH_TOKEN, REPO and NUMBER, and no package.
import { execFileSync } from 'node:child_process'
import { different, marker, markdown, platforms } from './report.mjs'

const { REPO, NUMBER } = process.env
const gh = (args, body) => execFileSync('gh', ['api', ...args, ...(body ? ['--input', '-'] : [])], { encoding: 'utf8', maxBuffer: 1 << 26, input: body && JSON.stringify({ body }) })

const reports = Object.keys(platforms).flatMap((platform) => {
  const json = process.env[`${platform.toUpperCase()}_REPORT`]
  if (!json) return []
  const report = { ...JSON.parse(json), platform }
  if (!/^[0-9a-f]{12}$/.test(report.digest)) throw new Error(`${platform}: the report has no digest`)
  return [{ report, page: process.env[`${platform.toUpperCase()}_PAGE`] }]
})
const start = '<!-- ui-screenshots'
const comments = JSON.parse(gh(['--paginate', '--slurp', `repos/${REPO}/issues/${NUMBER}/comments?per_page=100`])).flat()
const mine = comments.find((c) => c.user.login === 'github-actions[bot]' && c.body.startsWith(start))
const body = [
  marker(reports.map(({ report }) => report)),
  ...(reports.length ? reports.map(({ report, page }) => markdown(report, page)) : ['No screen changed.', '']),
  'A difference fails nothing. Whoever runs this pull request says which ones are meant ([how](https://github.com/leepokai/Codync/blob/dev/docs/guides/ui-screenshots.md)).',
].join('\n')
if (mine) {
  if (mine.body !== body) gh(['--method', 'PATCH', `repos/${REPO}/issues/comments/${mine.id}`], body)
} else if (reports.some(({ report }) => different(report))) {
  gh(['--method', 'POST', `repos/${REPO}/issues/${NUMBER}/comments`], body)
}
