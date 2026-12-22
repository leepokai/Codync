#!/usr/bin/env node
// Compares the pictures of the apps' screens before and after a change (docs/guides/ui-screenshots.md):
//
//   node tools/ui-screenshots/compare.mjs --before <dir> --after <dir> --out <dir> [--platform desktop]
//
// A folder holds `<theme>/<screen>.png` (`dark/chat-group.png`); two pictures of one path are compared, and any pixel
// that differs counts: both sides are drawn by the same browser or device, so a change nobody made is a picture that
// isn't steady, never noise to look away from. Writes to <out>:
//   report.json      what changed, was added or went away, and how many are the same
//   <platform>.html  the same for a person: one file, its pictures inside
//   before/, after/  the pictures that changed (added ones in after/, removed ones in before/)
// A difference is no failure: most are meant, so someone looks (docs/guides/after-code-change.md#ui-screenshots).
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { PNG } from './png.mjs'
import { headline, html } from './report.mjs'

/** The pictures under `dir`, as `<theme>/<screen>`. */
export const pictures = (dir) =>
  existsSync(dir) ? readdirSync(dir, { recursive: true }).map(String).filter((f) => f.endsWith('.png')).map((f) => f.slice(0, -4).replaceAll('\\', '/')).sort() : []

/** `png` at the top left of a clear `width` × `height` canvas, so pictures of two sizes compare too. */
export function onCanvas(png, width, height) {
  if (png.width === width && png.height === height) return png
  const canvas = new PNG({ width, height })
  PNG.bitblt(png, canvas, 0, 0, png.width, png.height, 0, 0)
  return canvas
}

/** How much of two pictures differs (`share` of the pixels), and the box around it. Null when they are the same. */
export function difference(before, after) {
  const width = Math.max(before.width, after.width)
  const height = Math.max(before.height, after.height)
  const [a, b] = [before, after].map((png) => onCanvas(png, width, height).data)
  let [pixels, left, top, right, bottom] = [0, width, height, -1, -1]
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4
      if (a.readUInt32LE(i) === b.readUInt32LE(i)) continue
      pixels++
      left = Math.min(left, x)
      right = Math.max(right, x)
      top = Math.min(top, y)
      bottom = y
    }
  }
  return pixels ? { share: pixels / (width * height), box: { x: left, y: top, width: right - left + 1, height: bottom - top + 1 } } : null
}

/** Where a report's page is; named after its platform, as the file is what one downloads from CI. */
export const page = (out, platform) => join(out, `${platform}.html`)

/** Compares two folders and writes the report to `out`, a folder of its own. */
export function compare({ before, after, out, platform, commits = {}, note }) {
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  const [was, is] = [pictures(before), pictures(after)]
  const file = (side, name) => join(out, side, `${name}.png`)
  // The same screens changed the same way give the same digest, so a push that leaves the pictures alone needs no new look.
  const digest = createHash('sha256')
  const save = (side, name, data) => {
    mkdirSync(dirname(file(side, name)), { recursive: true })
    writeFileSync(file(side, name), data)
    digest.update(`${side} ${name}\n`).update(data)
  }
  const changed = []
  for (const name of is.filter((n) => was.includes(n))) {
    const [a, b] = [before, after].map((dir) => readFileSync(join(dir, `${name}.png`)))
    const found = a.equals(b) ? null : difference(PNG.sync.read(a), PNG.sync.read(b))
    if (!found) continue
    save('before', name, a)
    save('after', name, b)
    changed.push({ name, ...found })
  }
  const added = is.filter((n) => !was.includes(n))
  const removed = was.filter((n) => !is.includes(n))
  for (const name of added) save('after', name, readFileSync(join(after, `${name}.png`)))
  for (const name of removed) save('before', name, readFileSync(join(before, `${name}.png`)))
  changed.sort((x, y) => y.share - x.share)
  const report = { platform, ...commits, ...(note && { note }), digest: digest.digest('hex').slice(0, 12), same: is.length - added.length - changed.length, changed, added, removed }
  writeFileSync(join(out, 'report.json'), `${JSON.stringify(report, null, 2)}\n`)
  writeFileSync(page(out, platform), html(report, (side, name) => readFileSync(file(side, name))))
  return report
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: { before: { type: 'string' }, after: { type: 'string' }, out: { type: 'string' }, platform: { type: 'string', default: 'desktop' } } })
  if (!values.before || !values.after || !values.out) throw new Error('compare.mjs needs --before, --after and --out')
  console.log(`${headline(compare(values))}. ${page(values.out, values.platform)}`)
}
