// The computer's side of `bot-browser.yaml`: a page to sign in on, and for each phone a bot whose own browser is on it and
// who asked the user to sign in there (host/tests/fixtures/team_agent.py plays it from the script.json in its folder).
// tools/maestro-run.mjs starts it before the flow and stops it after; SIGTERM deletes the bots.
//   node apps/maestro/bot-browser-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)"
import { writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'
import { api, leavingNothing } from './setup-host.mjs'

// The button fills the page below the fields, so that a touch in the middle of the picture presses it. It asks each kind of
// question a page can.
const PAGE = `<title>Shop</title><body style="font:48px sans-serif;margin:0">
  <input id=n autofocus placeholder=Name style="font:inherit;padding:24px;width:35%;margin:24px"><input id=t placeholder=Town style="font:inherit;padding:24px;width:35%">
  <button style="font:inherit;position:fixed;inset:140px 24px 24px" onclick="enter()">Sign in</button>
  <script>function enter() {
    if (!confirm('Sign in as ' + n.value + ' from ' + t.value + '?')) return
    const size = prompt('Which size?')
    alert('Size ' + size + ' it is')
    document.body.textContent = 'Welcome ' + n.value
  }</script>`

const agent = resolve(import.meta.dirname, '../../host/tests/fixtures/team_agent.py')
const site = createServer((_, answer) => answer.setHeader('content-type', 'text/html').end(PAGE)).listen(0, '127.0.0.1')
const made = []
leavingNothing(async () => {
  site.close()
  for (const botId of made) {
    await api('stop', { botId }).catch(() => {})
    await api('deleteBot', { botId }).catch(() => {})
  }
})

async function shopper(platform) {
  const { bot } = await api('createBot', {
    name: `Shopper ${platform}`, backend: 'custom', command: `python3 -X utf8 -u '${agent}'`, connectors: [], skills: [], notify: false,
  })
  made.push(bot.id)
  await api('updateBot', { id: bot.id, browser: true })
  const url = `http://127.0.0.1:${site.address().port}`
  writeFileSync(join(bot.cwd, 'script.json'), JSON.stringify([
    { when: 'soup', say: 'The shop needs you to sign in.', calls: [['browser', 'navigate', { url }], ['browser', 'ask_user', { reason: 'Please sign in to the shop.', done: 'Done', cannot: 'Not now' }]] },
    { when: 'Done', say: 'Signed in. Ordering now.', calls: [['browser', 'read', {}]] },
  ]))
  await api('send', { botId: bot.id, text: 'Order soup' })
  await until(async () => (await api('hello')).browser.open.some(({ botId, asks }) => botId === bot.id && asks), { timeout: 60_000, what: 'the bot asking the user to sign in' })
}

// A test's host never downloads the browser: only one that was given it has it (docs/features/bot-browser.md).
if ((await api('hello')).browser?.setup.state === 'ready') {
  for (const platform of ['ios', 'android']) await shopper(platform)
  console.log('ready')
} else {
  console.log('not here: this sandbox has no browser for its bots')
}
