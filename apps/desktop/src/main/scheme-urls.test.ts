import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isPairURL, PairLinkQueue, urlFromArgv } from './scheme-urls.ts'

const SCHEMES = ['codync', 'com.pokai.Codync']
const LINK = 'codync://pair?v=4&id=abc&sk=def&code=ghi'
const OAUTH = 'codync://oauth?code=xyz'

test('a link that arrives before the handler is installed is handed over, not dropped', () => {
  const queue = new PairLinkQueue(SCHEMES)
  // macOS: `open-url` runs while the app is still starting.
  assert.equal(queue.offer(LINK), true)
  assert.equal(queue.held, LINK)
  const seen: string[] = []
  queue.install((url) => {
    seen.push(url)
    return true
  })
  assert.deepEqual(seen, [LINK], 'the launch link reaches the Connect field')
  assert.equal(queue.held, null)
})

test('a link arriving after install goes straight to the handler', () => {
  const queue = new PairLinkQueue(SCHEMES)
  const seen: string[] = []
  queue.install((url) => {
    seen.push(url)
    return true
  })
  assert.equal(queue.offer(LINK), true)
  assert.deepEqual(seen, [LINK])
})

test('a URL that is not a pairing link is left to the OAuth path, even before install', () => {
  const queue = new PairLinkQueue(SCHEMES)
  assert.equal(queue.offer(OAUTH), false, 'a sign-in callback is not held as a link')
  assert.equal(queue.held, null)
})

test('the newest link wins over one still waiting', () => {
  const queue = new PairLinkQueue(SCHEMES)
  queue.offer(LINK)
  queue.offer('codync://pair?v=4&id=second')
  queue.install(() => true)
  assert.equal(queue.held, null)
})

test('a cold start reads the link from argv', () => {
  assert.equal(urlFromArgv(['/path/Codync.exe', LINK], SCHEMES), LINK)
  assert.equal(urlFromArgv(['/path/Codync.exe'], SCHEMES), undefined)
  // Case matters only in the scheme, which is compared lowercased.
  assert.equal(urlFromArgv(['CODYNC://pair?v=4'], SCHEMES), 'CODYNC://pair?v=4')
})

test('only a pair host counts, on one of the app schemes', () => {
  assert.equal(isPairURL(LINK, SCHEMES), true)
  assert.equal(isPairURL(OAUTH, SCHEMES), false)
  assert.equal(isPairURL('https://pair?v=4', SCHEMES), false)
  assert.equal(isPairURL('not a url', SCHEMES), false)
})
