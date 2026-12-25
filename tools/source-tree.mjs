// A Kotlin, Swift or Rust source as a tree of its brackets and strings, and each level of it as tokens: enough to follow
// a value through the code without a compiler (`text-flow.mjs`).

const CLOSES = { '(': ')', '[': ']', '{': '}' }
/** What stands for something filled in, in the words of a string. */
export const HOLE = '\u0001'

/** The words of a string with its escapes read. */
const unescaped = (words) => words
  .replace(/\\(?:u\{([0-9A-Fa-f]{1,6})\}|u([0-9A-Fa-f]{4})|x([0-9A-Fa-f]{2}))/g, (written, braced, four, byte) => {
    const code = parseInt(braced ?? four ?? byte, 16)
    return code > 0x10ffff ? written : String.fromCodePoint(code)
  })
  .replace(/\\\n\s*/g, '')
  .replace(/\\(.)/g, (_, char) => ({ n: '\n', r: '\r', t: '\t' })[char] ?? char)

/**
 * The source's brackets, strings and what the strings fill in (`hole`), as nodes `{ kind, start, end, from, to, parent,
 * children }` with `[from, to)` what is inside; a string also has its `words`. `bare` is the source with the comments and
 * the strings' own characters blanked, every other character where it was.
 */
export function parse(text, language) {
  const bare = text.split('')
  const root = { kind: 'file', start: 0, end: text.length, from: 0, to: text.length, parent: null, children: [] }
  let node = root
  let i = 0
  const open = (kind, start, from) => {
    const child = { kind, start, from, end: text.length, to: text.length, parent: node, children: [] }
    node.children.push(child)
    return (node = child)
  }
  const close = (to, end) => {
    Object.assign(node, { to, end })
    node = node.parent
  }
  const blank = (from, to) => {
    for (let at = from; at < to; at++) if (bare[at] !== '\n') bare[at] = ' '
  }
  const comment = () => {
    const from = i
    if (text.startsWith('//', i)) i = text.indexOf('\n', i) < 0 ? text.length : text.indexOf('\n', i)
    else {
      let depth = 0
      do {
        const mark = text.slice(i, i + 2)
        depth += mark === '/*' ? 1 : mark === '*/' ? -1 : 0
        i += mark === '/*' || mark === '*/' ? 2 : 1
      } while (depth && i < text.length)
    }
    blank(from, i)
  }
  const string = () => {
    const behind = text.slice(Math.max(0, i - 6), i)
    const raw = language === 'rust' && /(?:^|\W)(b?r(#*))$/.exec(behind)
    const bytes = language === 'rust' && /(?:^|\W)br?#*$/.test(behind)
    const hashes = raw ? raw[2] : language === 'swift' ? /#*$/.exec(behind)[0] : ''
    const quote = language !== 'rust' && text.startsWith('"""', i) ? '"""' : '"'
    const ends = quote + hashes
    const hole = { kotlin: '${', swift: `\\${hashes}(` }[language]
    const at = open('string', i - (raw ? raw[1].length : hashes.length), i + quote.length)
    const read = raw || hashes || (language === 'kotlin' && quote === '"""') ? (words) => words : unescaped
    at.words = ''
    let from = (i += quote.length)
    const keep = (filled) => {
      at.words += read(text.slice(from, i)) + filled
      blank(from, i)
    }
    while (i < text.length && !text.startsWith(ends, i) && (quote === '"""' || language === 'rust' || text[i] !== '\n')) {
      const name = language === 'kotlin' && text[i] === '$' && /^\$([A-Za-z_]\w*)/.exec(text.slice(i, i + 80))?.[1]
      if (name) {
        keep(HOLE)
        blank(i, i + 1)
        open('hole', i, i + 1)
        from = i += 1 + name.length
        close(i, i)
      } else if (hole && text.startsWith(hole, i)) {
        keep(HOLE)
        blank(i, i + hole.length)
        open('hole', i, i + hole.length)
        i += hole.length
        scan(CLOSES[hole.at(-1)])
        blank(i, i + 1)
        from = i + 1
        close(i, ++i)
      } else i += text[i] === '\\' && !raw && !hashes ? 2 : 1
    }
    keep('')
    if (bytes) at.words = ''
    const to = i
    if (text.startsWith(ends, i)) i += ends.length
    close(to, i)
  }
  function scan(until) {
    while (i < text.length && text[i] !== until) {
      const c = text[i]
      if (text.startsWith('//', i) || text.startsWith('/*', i)) comment()
      else if (c === '"') string()
      else if (c === "'") {
        const char = /^'(?:\\u?\{?\w+\}?|\\.|[^\\'\n])'/.exec(text.slice(i, i + 12))?.[0] ?? c
        blank(i + 1, i + char.length - 1)
        i += char.length
      } else if (CLOSES[c]) {
        open(c, i, ++i)
        scan(CLOSES[c])
        close(i, ++i)
      } else i++
    }
  }
  scan()
  return { root, bare: bare.join('') }
}

const TOKEN = /[A-Za-z_$][\w$]*|\d\w*(?:\.\d\w*)?|\?\.|\?:|\?\?|->|=>|[=!]==?|&&|\|\||<=|>=|\.\.[.<=]?|::|!!|\S/y
/** `<…>` after a name, when it holds types and not a comparison. */
const GENERICS = /<(?:->|[\w.?:&,\s'[\]()*+=;-]|<(?:->|[^<>]|<(?:->|[^<>])*>)*>)*>/y
/** A token an expression can't end with, and one that can't begin a statement: the line between them goes on. */
const OPEN_ENDED = new Set(['=', ',', '+', '-', '*', '/', '&', '|', '<', '?:', '??', '&&', '||', '->', '=>', ':', '?', '.', '?.', '::', '==', '!=', '===', '!==', 'else', 'return', 'in', 'by', 'is', 'as'])
const GOES_ON = new Set(['.', '?.', '?:', '??', '&&', '||', 'else', 'catch', '?', ':', '+', '='])
/** What a Rust statement that needs no `;` starts with. */
const RUST_BLOCKS = new Set(['if', 'match', 'for', 'while', 'loop', 'unsafe', 'impl', 'trait', 'fn', 'async', 'const', 'mod', 'struct', 'enum', 'pub', 'use', '#'])
/** What Kotlin puts a condition in brackets after. */
const ASKS = new Set(['if', 'while', 'for'])

/** One file: its tree, and its code as tokens, a level of brackets at a time. */
export class Source {
  constructor(file, text, language) {
    // `uses` and `globs`: what a Rust file's `use` lines take, which `Names` reads.
    Object.assign(this, { file, text, language, uses: new Map(), globs: [] }, parse(text, language))
    this.read(this.root)
  }

  read(level) {
    level.source = this
    level.tokens = this.tokens(level)
    level.children.forEach((child) => this.read(child))
  }

  line(at) {
    return this.text.slice(0, at).split('\n').length
  }

  /** What Rust calls the file, from its crate's folder down: `['host', 'app', 'roster']` for `host/src/app/roster.rs`, without the `mod` of a `mod.rs`. */
  get module() {
    const [, crate, file = ''] = /([\w-]+)\/src\/(.*?)\/?(?:\b(?:mod|lib|main))?\.rs$/.exec(this.file) ?? []
    return (this.path ??= [crate?.replaceAll('-', '_'), ...file.split('/')].filter(Boolean))
  }

  /** The package a Kotlin file is in. */
  get package() {
    return /^package ([\w.]+)/m.exec(this.bare)?.[1]
  }

  /** Whether a name means the one `other` has, by its import, else as one of the same package. */
  takes(name, other) {
    const [, from = this.package] = new RegExp(`^import ([\\w.]+)\\.${name}$`, 'm').exec(this.bare) ?? []
    return from === other.package
  }

  /** What a level holds, in order: `{ text, node?, types?, start, end, fresh }`, a bracket or a string as one token, and
   * with `fresh` the first of its line; `types` are the names in the `<…>` after it. */
  tokens(level) {
    const found = []
    let child = 0
    let fresh = false
    for (let i = level.from; i < level.to;) {
      const node = level.children[child]
      if (node && node.start <= i) {
        found.push({ text: node.kind, node, start: node.start, end: node.end, fresh })
        i = node.end
        child++
        fresh = false
        continue
      }
      if (/\s/.test(this.bare[i])) {
        if (this.bare[i++] === '\n') fresh = true
        continue
      }
      TOKEN.lastIndex = i
      let token = { text: TOKEN.exec(this.bare)[0], start: i, fresh }
      token.end = i += token.text.length
      // `collect::<Vec<_>>()`: the types of the name before.
      if (token.text === '::' && this.bare[i] === '<' && named(found.at(-1))) token = found.at(-1)
      else found.push(token)
      fresh = false
      GENERICS.lastIndex = i
      const types = this.bare[i] === '<' && named(token) && GENERICS.exec(this.bare)?.[0]
      if (types && !(node?.kind === 'string' && node.start < i + types.length)) {
        token.types = types.match(/[A-Za-z_]\w*(?:(?:\.|::)\w+)*/g) ?? []
        i += types.length
        while (level.children[child]?.start < i) child++
      }
    }
    return found
  }

  /** `tokens` cut into statements, or with `listed` into the items of a bracket. */
  split(tokens, listed) {
    const parts = [[]]
    tokens.forEach((token, i) => {
      const part = parts.at(-1)
      if (token.text === ';' || (token.text === ',' && (listed || this.language === 'rust'))) parts.push([])
      else if (!listed && part.length && token.fresh && this.ends(part, token, tokens[i + 1])) parts.push([token])
      else part.push(token)
    })
    return parts.filter((part) => part.length)
  }

  /** Whether a statement is over where a line begins with `next`, which `after` follows. */
  ends(part, next, after) {
    const last = part.at(-1)
    // The `else` of an `if`, not the last arm of a `when`.
    if (GOES_ON.has(next.text) && after?.text !== '->') return false
    // An arm of a `match` too.
    if (this.language === 'rust') return last.text === '{' && (RUST_BLOCKS.has(part[0].text) || part.at(-2)?.text === '=>')
    // `if (…)` goes on with what it does then, and `var bot: Bot?` is over.
    if (last.text === '(' && ASKS.has(part.at(-2)?.text)) return this.language !== 'kotlin'
    return !OPEN_ENDED.has(last.text) || (last.text === '?' && !/\s/.test(this.bare[last.start - 1]))
  }
}

/** Whether a token is a name or a word of the language. */
export const named = (token) => token !== undefined && !token.node && /^[A-Za-z_$]/.test(token.text)

/** What a bracket holds between its commas: the arguments of a call, the parameters of a function. */
export const itemsOf = (node) => node.source.split(node.tokens, true)

/** What a member is read off: the tokens before the dot at `dot`, back to where that expression begins. */
export function receiver(tokens, dot) {
  let from = dot
  while (from > 0) {
    const last = tokens[from - 1]
    if (!last.node && !named(last) && !['!', '!!', '?'].includes(last.text)) break
    from--
    if (named(last)) {
      if (!['.', '?.', '::'].includes(tokens[from - 1]?.text)) break
      from--
    }
  }
  return tokens.slice(from, dot)
}
