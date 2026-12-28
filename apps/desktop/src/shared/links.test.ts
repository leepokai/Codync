import assert from 'node:assert/strict'
import { test } from 'node:test'
import { isWebLink } from './links.ts'

test('only web and mail links open: a path on the computer is plain text (#779)', () => {
  for (const url of ['https://codync.dev', 'HTTPS://codync.dev', 'http://localhost:3000', 'Mailto:a@b.c']) assert.equal(isWebLink(url), true, url)
  for (const url of ['/Users/me/report.md', 'report.md', 'file:///tmp/a.md', '~/a.md', 'C:\\a.md', 'javascript:alert(1)']) assert.equal(isWebLink(url), false, url)
})
