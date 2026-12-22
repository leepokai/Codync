#!/usr/bin/env node
// Compares the pictures of the apps' screens before and after a change (docs/guides/ui-screenshots.md):
//
//   node tools/ui-screenshots/compare.mjs --before <dir> --after <dir> --out <dir> [--title Desktop]
//
// A folder holds `<theme>/<screen>.png` (`dark/group-chat.png`); two pictures of one path are compared, and any pixel
// that differs counts: both sides are drawn by the same browser or device, so a change nobody made is a picture that
// isn't steady, never noise to look away from. Writes to <out>:
//   report.json   what changed, was added or went away, and how many are the same
//   report.html   the same for a person: one file, its pictures inside
//   before/, after/, diff/   the pictures that changed (added ones in after/, removed ones in before/)
// A difference is no failure: most are meant, so someone looks (docs/guides/after-code-change.md#ui-screenshots).
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import pixelmatch from 'pixelmatch'
import { PNG } from 'pngjs'
import { html } from './report.mjs'

/** The pictures under `dir`, as `<theme>/<screen>`. */
export const pictures = (dir) =>
  existsSync(dir) ? readdirSync(dir, { recursive: true }).map(String).filter((f) => f.endsWith('.png')).map((f) => f.slice(0, -4).replaceAll('\\', '/')).sort() : []

/** `png` at the top left of a clear `width` × `height` canvas, so pictures of two sizes compare too. */
function onCanvas(png, width, height) {
  if (png.width === width && png.height === height) return png
  const canvas = new PNG({ width, height })
  PNG.bitblt(png, canvas, 0, 0, png.width, png.height, 0, 0)
  return canvas
}

/** Two pictures: how many pixels differ, the box around them, and the picture that marks them. Null when they are the same. */
export function difference(before, after) {
  const width = Math.max(before.width, after.width)
  const height = Math.max(before.height, after.height)
  const [a, b] = [before, after].map((png) => onCanvas(png, width, height))
  const diff = new PNG({ width, height })
  const pixels = pixelmatch(a.data, b.data, diff.data, width, height, { threshold: 0, includeAA: true, alpha: 0.2, diffColor: [230, 0, 90] })
  if (!pixels) return null
  let [left, top, right, bottom] = [width, height, -1, -1]
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4
      if (a.data.readUInt32LE(i) === b.data.readUInt32LE(i)) continue
      left = Math.min(left, x)
      right = Math.max(right, x)
      top = Math.min(top, y)
      bottom = y
    }
  }
  return { pixels, share: pixels / (width * height), box: { x: left, y: top, width: right - left + 1, height: bottom - top + 1 }, diff }
}

/** Compares two folders and writes the report to `out`, a folder of its own. */
export function compare({ before, after, out, title, commits = {} }) {
  rmSync(out, { recursive: true, force: true })
  const [was, is] = [pictures(before), pictures(after)]
  const file = (side, name) => join(out, side, `${name}.png`)
  const save = (side, name, data) => {
    mkdirSync(dirname(file(side, name)), { recursive: true })
    writeFileSync(file(side, name), data)
  }
  const changed = []
  for (const name of is.filter((n) => was.includes(n))) {
    const [a, b] = [before, after].map((dir) => readFileSync(join(dir, `${name}.png`)))
    const found = a.equals(b) ? null : difference(PNG.sync.read(a), PNG.sync.read(b))
    if (!found) continue
    save('before', name, a)
    save('after', name, b)
    save('diff', name, PNG.sync.write(found.diff))
    changed.push({ name, pixels: found.pixels, share: found.share, box: found.box })
  }
  const added = is.filter((n) => !was.includes(n))
  const removed = was.filter((n) => !is.includes(n))
  for (const name of added) save('after', name, readFileSync(join(after, `${name}.png`)))
  for (const name of removed) save('before', name, readFileSync(join(before, `${name}.png`)))
  changed.sort((x, y) => y.share - x.share)
  const report = { title, ...commits, same: is.length - added.length - changed.length, changed, added, removed }
  mkdirSync(out, { recursive: true })
  writeFileSync(join(out, 'report.json'), `${JSON.stringify(report, null, 2)}\n`)
  writeFileSync(join(out, 'report.html'), html(report, (side, name) => readFileSync(file(side, name))))
  return report
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: { before: { type: 'string' }, after: { type: 'string' }, out: { type: 'string' }, title: { type: 'string', default: 'Screens' } } })
  if (!values.before || !values.after || !values.out) throw new Error('compare.mjs needs --before, --after and --out')
  const { same, changed, added, removed } = compare(values)
  console.log(`${values.title}: ${changed.length} changed, ${added.length} added, ${removed.length} removed, ${same} the same. ${join(values.out, 'report.html')}`)
}
