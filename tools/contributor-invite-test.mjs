// Self-check for tools/contributor-invite.mjs against a fake gh and git: node tools/contributor-invite-test.mjs
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { invite, message } from './contributor-invite.mjs'

const repo = 'leepokai/Codync'
const users = {
  11: { login: 'first', type: 'User' },
  12: { login: 'earlier', type: 'User' },
  13: { login: 'merged', type: 'User' },
  14: { login: 'Copilot', type: 'Bot' },
  109857817: { login: 'leepokai', type: 'User' },
  16: { login: 'broken', type: 'User' },
  17: { login: 'squashed', type: 'User' },
}
const trailer = (id, login = 'x') => `Co-authored-by: Name <${id}+${login}@users.noreply.github.com>`
const prCommits = [
  ['a1', `fix: one\n\n${trailer(11)}\n${trailer(12)}\n${trailer(109857817)}`],
  ['a2', `fix: two\n\n${trailer(11)}\n${trailer(13)}\n${trailer(14)}\n${trailer(15)}\n${trailer(16)}\nCo-authored-by: Old <old@users.noreply.github.com>`],
]
// Commits on dev: an older one, with a control character git allows in a message, credits 12; this pull request's own credit 11 again and must not count.
const history = [['m', 'merge'], ['a2', prCommits[1][1]], ['a1', prCommits[0][1]], ['old', `fix: before\x1e\n\n${trailer(12)}`]]

/** `posted` is what's already commented on the pull request, as [author, body]. */
function fakes(pull = {}, posted = []) {
  const comments = []
  const gh = (args) => {
    const [cmd, path] = args
    if (cmd === 'pr') return args[args.indexOf('--author') + 1] === 'merged' ? '1\n' : '0\n'
    if (path === `repos/${repo}/pulls/30`) {
      return JSON.stringify({ merged_at: 'now', base: { ref: 'dev' }, user: { login: 'leepokai' }, head: { repo: { full_name: repo } }, merge_commit_sha: 'm', ...pull })
    }
    if (args.includes(`repos/${repo}/pulls/30/commits`)) return prCommits.map((c) => JSON.stringify(c)).join('\n') + '\n'
    const id = path.match(/^user\/(\d+)$/)?.[1]
    if (id === '15') throw Object.assign(new Error('gh failed'), { stderr: 'gh: Not Found (HTTP 404)' })
    if (id) return JSON.stringify(users[id])
    if (args.includes('--paginate') && args.includes(`repos/${repo}/issues/30/comments`)) {
      assert.match(args.at(-1), /select\(\.user\.login == "github-actions\[bot\]"\)/)
      return posted.filter(([author]) => author === 'github-actions[bot]').map(([, body]) => JSON.stringify(body)).join('\n')
    }
    if (path === `repos/${repo}/issues/30/comments`) {
      if (args.includes(`body=${message('broken')}`)) throw Object.assign(new Error('gh failed'), { stderr: 'HTTP 502' })
      comments.push(args.at(-1))
      return '{}'
    }
    throw new Error(`unexpected gh ${args.join(' ')}`)
  }
  const git = (args) => {
    assert.equal(args.at(-1), 'm')
    if (args[1] === '-1') return `merge\n\n${trailer(17)}\n`
    const needle = args.find((a) => a.startsWith('--grep=')).slice('--grep='.length)
    const format = args.find((a) => a.startsWith('--format=')).slice('--format='.length)
    const print = ([sha, body]) => format.replace(/%(H|B|n|x[0-9a-f]{2})/g, (_, f) =>
      ({ H: sha, B: body, n: '\n' })[f] ?? String.fromCharCode(parseInt(f.slice(1), 16)))
    return history.filter(([, body]) => body.includes(needle)).map(print).join(args.includes('-z') ? '\0' : '\n')
  }
  return { gh, git, comments }
}

let f = fakes()
assert.deepEqual(invite('30', { repo, ...f }), {
  counts: { invited: 2, already_invited: 2, maintainer: 1, bot: 1, unknown_account: 1, failed: 1 },
  invited: ['first', 'squashed'],
})
assert.deepEqual(f.comments, [`body=${message('first')}`, `body=${message('squashed')}`])

f = fakes()
assert.deepEqual(invite('30', { repo, ...f, dryRun: true }).invited, ['first', 'broken', 'squashed'])
assert.deepEqual(f.comments, [])

// A rerun after a partial failure skips who this pull request's comments already invited; only the workflow's count.
f = fakes({}, [['github-actions[bot]', message('first')], ['someone', message('squashed')]])
assert.deepEqual(invite('30', { repo, ...f }).invited, ['squashed'])
assert.deepEqual(f.comments, [`body=${message('squashed')}`])

// Only our own pull requests merged into dev: never an outside one, main, a fork's branch or an unmerged one.
for (const pull of [{ user: { login: 'someone' } }, { base: { ref: 'main' } }, { head: { repo: { full_name: 'fork/Codync' } } }, { merged_at: null }]) {
  f = fakes(pull)
  assert.deepEqual(invite('30', { repo, ...f }), { counts: { not_ours: 1 }, invited: [] })
  assert.deepEqual(f.comments, [])
}

// The words are the workflow's first-merged-PR comment, word for word.
const workflow = readFileSync(new URL('../.github/workflows/contributor.yml', import.meta.url), 'utf8')
assert.ok(workflow.includes('body="Thanks for $what, @$AUTHOR! Join the Codync Discord with the **$role** role in one step: https://discord.codync.dev"'))
assert.equal(message('x'), 'Thanks for your first merged contribution, @x! Join the Codync Discord with the **Contributor** role in one step: https://discord.codync.dev')
console.log('contributor-invite ok')
