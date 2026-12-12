import assert from 'node:assert/strict'
import { test } from 'node:test'
import { bareLinkPattern, bareUrlLength, isBareWebUrl, isWebLink } from './links.ts'

test('only web and mail links open: a path on the computer is plain text (#779)', () => {
  for (const url of ['https://codync.dev', 'HTTPS://codync.dev', 'http://localhost:3000', 'Mailto:a@b.c']) assert.equal(isWebLink(url), true, url)
  for (const url of ['/Users/me/report.md', 'report.md', 'file:///tmp/a.md', '~/a.md', 'C:\\a.md', 'javascript:alert(1)']) assert.equal(isWebLink(url), false, url)
})

function scanned(text: string): string | null {
  bareLinkPattern.lastIndex = 0
  const m = bareLinkPattern.exec(text)
  return m?.[0] ?? null
}

test('a bare http or https URL is found wherever prose puts it', () => {
  assert.equal(scanned('see https://codync.dev/docs end'), 'https://codync.dev/docs')
  assert.equal(scanned('http://localhost:3000/a?b=1&c=2#d'), 'http://localhost:3000/a?b=1&c=2#d')
  assert.equal(scanned('HTTPS://CODYNC.DEV upper'), 'HTTPS://CODYNC.DEV')
  assert.equal(scanned('(https://codync.dev)'), 'https://codync.dev)')
  assert.equal(scanned('https://a.dev first, then https://b.dev'), 'https://a.dev')
})

test('a scan ends at whitespace, angle brackets, backticks and quotes', () => {
  assert.equal(scanned('https://a.dev next'), 'https://a.dev')
  assert.equal(scanned('https://a.dev\nline'), 'https://a.dev')
  assert.equal(scanned('`https://a.dev`'), 'https://a.dev')
  assert.equal(scanned('<https://a.dev>'), 'https://a.dev')
  assert.equal(scanned('"https://a.dev"'), 'https://a.dev')
})

test('no URL starts inside a word or another scheme, but glued CJK links', () => {
  for (const text of ['xhttps://a.dev', '1https://a.dev', 'ftp://a.dev', 'javascript:alert(1)']) {
    assert.equal(scanned(text), null, text)
  }
  assert.equal(scanned('见https://a.dev'), 'https://a.dev', 'glued CJK links: CJK prose has no spaces')
  assert.equal(scanned('see xhttps://a.dev then https://b.dev'), 'https://b.dev', 'a later real one still links')
})

test('trailing punctuation stays out of the URL', () => {
  for (const mark of ['.', ',', '!', '?', ':', ';', '*', '_', '~', "'"]) {
    assert.equal(bareUrlLength(`https://a.dev/x${mark}`), 'https://a.dev/x'.length, mark)
  }
  assert.equal(bareUrlLength('https://a.dev/x...'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://a.dev/x.)'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://a.dev/path?x=1'), 'https://a.dev/path?x=1'.length, 'interior punctuation keeps')
  assert.equal(bareUrlLength('https://a.dev/~user'), 'https://a.dev/~user'.length)
})

test('closing brackets stay out unless the URL opens them', () => {
  assert.equal(bareUrlLength('https://a.dev/x)'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://en.wikipedia.org/wiki/A_(b)'), 'https://en.wikipedia.org/wiki/A_(b)'.length, 'balanced parens keep')
  assert.equal(bareUrlLength('https://en.wikipedia.org/wiki/A_(b))'), 'https://en.wikipedia.org/wiki/A_(b)'.length, 'one extra closer goes')
  assert.equal(bareUrlLength('https://a.dev/x]'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://[::1]:8080/a'), 'https://[::1]:8080/a'.length, 'IPv6 brackets keep')
  assert.equal(bareUrlLength('https://a.dev/x}'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://a.dev/x>'), 'https://a.dev/x'.length)
  assert.equal(bareUrlLength('https://a.dev/x).'), 'https://a.dev/x'.length, 'punctuation after the closer goes too')
})

test('a long suffix of closing brackets trims without recounting it', () => {
  assert.equal(bareUrlLength(`https://a.dev/${')'.repeat(5000)}`), 'https://a.dev/'.length)
})

test('a scanned URL needs a host a browser can open', () => {
  for (const url of ['https://codync.dev', 'http://localhost', 'https://[::1]/', 'https://b.example.com']) assert.equal(isBareWebUrl(url), true, url)
  for (const url of ['https://', 'https://?', 'https://.', 'https:///path']) assert.equal(isBareWebUrl(url), false, url)
})
