// The host's Rust code that takes `/tmp` for a folder that is there, for `tmp-folder` in tools/repo-lint.mjs: macOS and
// Linux have one, Windows doesn't. What isn't compiled for Windows may, and what asks for the system it runs on; both
// are read off the code's `cfg`s and rustfmt's indentation.

/** The folder itself, inside a JSON text too, a name made up under it, and a call that opens something under it. */
const TMP = String.raw`"/tmp/?\\?"|(format!|fs::[a-z_]+|File::[a-z_]+|current_dir)\(&?"/tmp/`

const indent = (line) => line.search(/\S/)

/** How surely a `cfg` condition holds on Windows: 1 always, 0 never, 0.5 where Windows alone doesn't settle it (`test`). */
const onWindows = (condition) => {
  const [, word, inside] = condition.trim().match(/^(all|any|not)\((.*)\)$/) ?? []
  if (!word) return /\bwindows\b/.test(condition) ? 1 : /^\s*(unix|target_os|target_family)\b/.test(condition) ? 0 : 0.5
  const parts = inside.match(/(?:[^,()]|\((?:[^()]|\([^()]*\))*\))+/g).map(onWindows)
  return { all: Math.min(...parts), any: Math.max(...parts), not: 1 - parts[0] }[word]
}

/** Whether a line sets Windows apart: `#[cfg(unix)]`, which leaves it out, or code that asks: `if cfg!(windows) {`. */
const setsApart = (text) => {
  const attribute = text.match(/^#!?\[cfg\((.*)\)\]/)?.[1]
  return attribute ? onWindows(attribute) === 0 : /\bcfg!\(.*\b(windows|unix|target_os|target_family)\b/.test(text)
}

/** Whether Windows is set apart on line `i`, or for a block it stands in, by the line that opens it or its attributes. */
const windowsApart = (lines, i) => {
  let column = indent(lines[i])
  /** What the next line up at `column` can be to the code below it: its `start`, then an `attribute`, then neither. */
  let above = 'start'
  for (let j = i; j >= 0; j -= 1) {
    const at = indent(lines[j])
    const text = lines[j].trim()
    if (at >= 0 && at < column && /[{([]$/.test(text)) [column, above] = [at, 'start']
    else if (at !== column || !above) continue
    // `) -> Hub {`, `} else {` and a `{` by itself end what started further up.
    if (above === 'start') above = /^([)\]}]|\{$|where$)/.test(text) ? 'start' : 'attribute'
    else if (!/^(#|\/\/|\)\])/.test(text)) above = undefined
    if (above && setsApart(text)) return true
  }
  return false
}

/** Whether Windows is set apart for all of `file`: by an attribute of its own, or where its parent declares the module. */
const fileApart = (src, file) => {
  if (src.read(file).split('\n').some((line) => line.startsWith('#![') && setsApart(line))) return true
  const [, folder, name] = file.replace(/\/mod\.rs$/, '.rs').match(/^(.*)\/([^/]+)\.rs$/)
  // The root of a crate.
  if (['lib', 'main'].includes(name)) return false
  const parent = [`${folder}/mod.rs`, `${folder}.rs`, `${folder}/lib.rs`, `${folder}/main.rs`].find(src.exists)
  if (!parent) return false
  const lines = src.read(parent).split('\n')
  const declares = new RegExp(`^\\s*(pub(\\([^)]*\\))? )?mod ${name};`)
  const declared = lines.findIndex((line) => declares.test(line))
  return (declared >= 0 && windowsApart(lines, declared)) || fileApart(src, parent)
}

/** The lines that count on `/tmp` where the code runs on Windows too. */
export const tmpFolder = (src) => src.grep(TMP, ['host/*.rs']).filter((hit) => {
  const [, file, line] = hit.match(/^(.+?):(\d+):/)
  return !windowsApart(src.read(file).split('\n'), line - 1) && !fileApart(src, file)
})
