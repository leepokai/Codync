// What the names in an app's Kotlin, Swift or Rust sources stand for: the functions, types and values they define, and
// which of them a name or a call means where it stands. Read without a compiler (`source-tree.mjs`), so it knows names
// and the types written beside them; where a name could mean two things it says nothing.
import { dirname } from 'node:path'
import { Settled } from './settled.mjs'
import { itemsOf, named, receiver, Source } from './source-tree.mjs'

const TYPE_WORDS = new Set(['class', 'struct', 'enum', 'extension', 'object', 'interface', 'protocol', 'actor', 'impl', 'trait'])
const FUNCTION_WORDS = new Set(['fun', 'func', 'fn', 'init'])
export const VALUE_WORDS = new Set(['val', 'var', 'let', 'const', 'static'])
const DEFINING = new Set([...TYPE_WORDS, ...FUNCTION_WORDS, ...VALUE_WORDS])
const CONDITIONS = new Set(['if', 'guard', 'while', 'else', '}'])
const DOTS = new Set(['.', '?.', '::'])
const SELF = new Set(['self', 'this', 'Self'])
/** What the names of our Rust crates begin with where a file takes something from one: `codync_agent` for `crates/agent`. */
const CRATE = 'codync_'
/** The kinds of a Rust `enum` that only say whether there is a thing. */
const WRAPS = new Set(['Some', 'Ok', 'Err'])
/** What each language calls a choice between values. */
export const CHOICE = { kotlin: 'when', swift: 'switch', rust: 'match' }
/** Calls whose value is what their block says, with the thing they are called on handed to it. */
export const HANDS_ON = new Set([
  'let', 'map', 'mapIndexed', 'mapNotNull', 'flatMap', 'compactMap', 'forEach', 'forEachIndexed', 'joinToString',
  'filter_map', 'flat_map', 'and_then', 'map_or', 'map_or_else', 'then', 'then_some',
])
/** Calls whose value is what their block says. */
export const GIVES_BLOCK = new Set(['run', 'with', 'remember', 'rememberSaveable', 'derivedStateOf', 'getOrElse'])
/** Calls that put what they are given into the list or the text they are called on. */
const ADDS = new Set(['push', 'push_str', 'extend', 'insert', 'add', 'addAll', 'append'])
/** Calls that hand each thing of their first argument to their block. */
const EACH = new Set(['ForEach', 'items', 'itemsIndexed', 'Crossfade', 'AnimatedContent'])

/** A Rust module for tests alone: it closes its source, or stands in a file or folder of its own. */
const TESTS = /^#\[cfg\((?:all\()?test\b.*\n(?:#\[path = "(.+)"\]\n|#.*\n)*(?:pub(?:\([^)]*\))? )?mod (\w+)(?: \{|(;))/gm

/** Rust's sources without what only their tests read. */
function untested(files) {
  const apart = []
  const kept = files.map(({ file, text }) => {
    const inside = file.replace(/(?:\/(?:mod|lib|main))?\.rs$/, '')
    const modules = [...text.matchAll(TESTS)]
    apart.push(...modules.map(([, path, name]) => (path ? `${dirname(file)}/${path}` : `${inside}/${name}`)))
    return { file, text: text.slice(0, modules.find(([, , , elsewhere]) => !elsewhere)?.index) }
  })
  return kept.filter(({ file }) => !apart.some((path) => file === path || file === `${path}.rs` || file.startsWith(`${path}/`)))
}

/** Where a `match` arm that ends without a comma does: after its `{ … }`, or that of an `if … else …`, a `match` or the like. */
function blockEnd(tokens, start) {
  const brace = (from) => tokens.findIndex(({ node }, i) => i >= from && node?.kind === '{')
  if (tokens[start]?.node?.kind === '{') return start + 1
  if (!['if', 'match', 'unsafe', 'loop', 'while', 'for'].includes(tokens[start]?.text)) return 0
  let end = brace(start) + 1
  while (end && tokens[end]?.text === 'else') end = brace(end) + 1
  return end && !['.', '?'].includes(tokens[end]?.text) ? end : 0
}

/**
 * The definitions in an app's sources, by name. A function is `{ params, value | block, types, owner?, makes? }` (`makes`:
 * it is an `init`), a type `{ params?, block?, enumerated?, extends? }`, a value `{ value?, block?, types, slot? }`; each
 * with its `source` and `level`, the brackets it stands in. A parameter is `{ name, label, types, value? }`.
 */
export class Names {
  constructor(files, language) {
    this.language = language
    this.calls = new Map()
    this.functions = new Map()
    this.types = new Map()
    /** The types by what they are a kind of: `enum Phase: Codable` by `Codable`. */
    this.kinds = new Map()
    this.assignments = new Map()
    /** The Kotlin values that belong to another type: `val Status.title`. */
    this.extensions = new Map()
    /** What Rust's struct literals give each field: `Fields.title` of `Fields { title: … }`. */
    this.literals = new Map()
    /** The types of values, and what calls mean. */
    this.meanings = new Settled()
    // By their paths: the order they come in tells nothing.
    this.sources = (language === 'rust' ? untested(files) : files).toSorted((one, other) => (one.file < other.file ? -1 : 1)).map(({ file, text }) => new Source(file, text, language))
    /** The Rust files by what they are called, and the values each has by itself, by name. */
    this.modules = new Map(this.sources.map((source) => [source.module.join('::'), source]))
    /** What else Rust's files call a thing: `access_row` for the `row` of `use super::mcp_access::row as access_row`. */
    this.aliases = new Map()
    this.constants = new Map()
    for (const { root } of this.sources) this.index(root)
    for (const { root } of this.sources) for (const [name, made] of root.names) made.forEach((one) => this.add(this.constants, name, one))
  }

  add(map, name, value) {
    if (map.has(name)) map.get(name).push(value)
    else map.set(name, [value])
  }

  /** What a level of brackets, and those in it, define and call. */
  index(level) {
    const { source, tokens } = level
    level.names = new Map()
    if (level.kind === '{' || level.kind === 'file') {
      for (const statement of source.split(tokens)) {
        for (const { node } of statement) if (node) node.statement = statement
        this.declare(level, statement)
      }
    }
    if (this.language === 'rust') {
      this.declareArms(level)
      this.declareClosures(level)
    }
    tokens.forEach(({ node }, i) => {
      if (node?.kind === '{' && this.language === 'rust') return this.declareLiteral(level, tokens, i)
      if (node?.kind !== '(') return undefined
      const macro = tokens[i - 1]?.text === '!' && named(tokens[i - 2]) ? 1 : 0
      const at = tokens[i - 1 - macro]
      if (at?.text === 'when') return this.declareSubject(level, node)
      if (!named(at) || (at.end + macro !== node.start && !at.types)) return undefined
      const before = tokens[i - 2 - macro]
      const type = level.role?.type
      // An entry of an `enum`: `Done("done")`, which is no call of a type named `Done`.
      if (type?.enumerated && (!before || before.node || before.text === ',')) return type.entries.push({ level, node, name: at.text })
      const on = DOTS.has(before?.text) ? receiver(tokens, i - 2 - macro) : undefined
      if (on && ADDS.has(at.text)) this.declareAdded(level, node, on)
      return this.add(this.calls, at.text + '!'.repeat(macro), { source, node, level, name: at.text, on, sure: before?.text === '::' })
    })
    level.children.forEach((child) => this.index(child))
  }

  declare(level, tokens) {
    if (this.language === 'swift') this.declareBound(level, tokens)
    if (this.language === 'rust') this.declareLoop(level, tokens)
    if (this.language === 'rust' && level.role?.type?.fields) return this.declareField(level, tokens)
    const use = this.language === 'rust' ? tokens.findIndex(({ text }) => text === 'use') : -1
    // Not the `use<'_>` of a type, `impl Iterator + use<'_>`.
    if (use >= 0 && (named(tokens[use + 1]) || tokens[use + 1]?.text === ':' || tokens[use + 1]?.node?.kind === '{')) return this.declareUse(level.source, tokens.slice(use + 1))
    const defines = (i) => tokens[i]?.text === 'init' || (DEFINING.has(tokens[i]?.text) && (named(tokens[i + 1]) || tokens[i + 1]?.text === '<' || VALUE_WORDS.has(tokens[i].text)))
    // The last of `static func` and `enum class` is the one that tells.
    const key = tokens.findIndex((_, i) => defines(i) && !defines(i + 1))
    const marks = tokens.slice(0, Math.max(key, 0)).map(({ text }) => text)
    const made = { source: level.source, level, hidden: this.language === 'rust' ? !marks.includes('pub') : marks.includes('private') || marks.includes('fileprivate') }
    const word = tokens[key]?.text
    if (FUNCTION_WORDS.has(word)) this.declareFunction(made, tokens, key)
    else if (TYPE_WORDS.has(word)) this.declareType(made, tokens, key)
    else if (VALUE_WORDS.has(word)) {
      if (this.language === 'rust' && word === 'let') this.declareLet(level, tokens)
      else if (CONDITIONS.has(tokens[0].text)) this.declareUnwrapped(made, tokens)
      else this.declareValue(made, tokens, key)
    } else this.declareAssignment(level, tokens)
  }

  /** `use super::tasks::{self, Task as Work}`: the path of each name a Rust file takes, and of each module it takes all of (`globs`). */
  declareUse(source, tokens, before = []) {
    const words = tokens.filter(named).map(({ text }) => text)
    const as = words.indexOf('as')
    const path = [...before, ...(as < 0 ? words : words.slice(0, as))]
    const last = tokens.at(-1)
    if (last.node) return itemsOf(last.node).forEach((item) => this.declareUse(source, item, path))
    if (last.text === '*') return source.globs.push(path)
    if (path.at(-1) === 'self') path.pop()
    if (as >= 0) this.add(this.aliases, path.at(-1), words[as + 1])
    return source.uses.set(as < 0 ? path.at(-1) : words[as + 1], path)
  }

  declareFunction(made, tokens, key) {
    const open = tokens.findIndex(({ node }, i) => i > key && node?.kind === '(')
    if (open < 0) return
    const type = enclosing(made.level, 'type')
    const makes = tokens[key].text === 'init'
    const equals = this.language === 'kotlin' ? tokens.findIndex(({ text }, i) => i > open && text === '=') : -1
    const name = makes ? type?.name : tokens[open - 1].text
    const of = tokens[open - 2]?.text === '.' ? tokens[open - 3]?.text : undefined
    const types = typeNames(tokens, open + 1).map((one) => (one === 'Self' && type ? type.name : one))
    Object.assign(made, { kind: 'function', name, makes, owner: of ?? type?.name, trait: type?.trait, params: this.params(tokens[open].node), types })
    if (equals < 0) made.block = tokens.find(({ node }, i) => i > open && node?.kind === '{')?.node
    else made.value = tokens.slice(equals + 1)
    if (!local(made.level)) this.add(this.functions, name, made)
    this.add(made.level.names, `${name}()`, made)
    if (made.block) made.block.role = { function: made }
    else for (const { node } of tokens.slice(open + 1)) if (node) node.role ??= { inside: made }
  }

  declareType(made, tokens, key) {
    const word = tokens[key].text
    // `impl Display for Task {`: more of `Task`.
    const of = word === 'impl' ? tokens.findIndex(({ text, node }) => text === 'for' || node?.kind === '{') : -1
    const last = (from) => {
      let at = from
      while (tokens[at + 1]?.text === '.' || tokens[at + 1]?.text === '::') at += 2
      return at
    }
    const at = last(tokens[of]?.text === 'for' ? of + 1 : key + 1)
    if (!named(tokens[at])) return
    const block = tokens.find(({ node }, i) => i > at && node?.kind === '{')?.node
    const params = this.language === 'kotlin' && tokens.find(({ node }, i) => node?.kind === '(' && (i === at + 1 || (i > at && tokens[i - 1].text === 'constructor')))
    Object.assign(made, {
      kind: 'type',
      name: tokens[at].text,
      trait: tokens[of]?.text === 'for' ? tokens[last(key + 1)].text : undefined,
      owner: enclosing(made.level, 'type')?.name,
      params: params ? this.params(params.node) : undefined,
      block,
      enumerated: tokens.slice(0, key + 1).some(({ text }) => text === 'enum'),
      entries: [],
      extends: word === 'extension' || word === 'impl',
      fields: word === 'struct' && this.language === 'rust',
      kindOf: typeNames(tokens, at + 1),
    })
    this.add(this.types, made.name, made)
    for (const kind of new Set(made.kindOf)) this.add(this.kinds, kind, made)
    if (block) block.role = { type: made }
  }

  declareValue(made, tokens, key) {
    let at = key + 1
    while (VALUE_WORDS.has(tokens[at]?.text) || tokens[at]?.text === 'mut') at++
    // `val Status.title`: a property of another type.
    let owner
    for (; tokens[at + 1]?.text === '.'; at += 2) owner = tokens[at].text
    const equals = tokens.findIndex(({ text }, i) => i > at && (text === '=' || text === 'by'))
    const block = tokens.find(({ node }, i) => i > at && node?.kind === '{')?.node
    Object.assign(made, { kind: 'value', name: tokens[at]?.text, owner, at: tokens[key].start, types: typeNames(tokens, at + 1), parts: partNames(tokens, at + 1) })
    if (equals >= 0) made.value = tokens.slice(equals + 1)
    else if (block && (this.language === 'swift' || tokens.some(({ text }) => text === 'get'))) {
      made.block = block
      block.role = { value: made }
    }
    if (owner) this.add(this.extensions, made.name, made)
    else if (tokens[at]?.node) names(tokens.slice(at, at + 1)).forEach((name, slot) => this.add(made.level.names, name, { ...made, name, slot }))
    else if (tokens[at]) this.add(made.level.names, made.name, made)
  }

  /** `when (val phase = session.phase) {`: a value for its arms. */
  declareSubject(level, { tokens }) {
    const key = tokens.findIndex(({ text }) => VALUE_WORDS.has(text))
    if (key >= 0) this.declareValue({ source: level.source, level }, tokens, key)
  }

  /** `case let .failed(message)`: a value that is what the `.failed(…)`s hold there. */
  declareBound(level, tokens) {
    tokens.forEach(({ text }, i) => {
      if (text !== 'case') return
      const at = tokens.findIndex(({ node }, j) => j > i && node?.kind === '(' && tokens[j - 2]?.text === '.')
      if (at < 0 || at > i + 5) return
      const { node } = tokens[at]
      itemsOf(node).forEach((part, place) => {
        const name = part.at(-1)
        if (named(name)) this.add(level.names, name.text, { source: level.source, level, kind: 'value', name: name.text, types: [], held: { by: tokens[at - 1].text, place } })
      })
    })
  }

  /** `if let a = b, let c = d {`: each a value of its own. One named like what it unwraps is that. */
  declareUnwrapped(made, tokens) {
    const body = tokens.findIndex(({ node, text }) => node?.kind === '{' || text === 'else')
    for (const part of made.source.split(tokens.slice(0, body < 0 ? undefined : body), true)) {
      const key = part.findIndex(({ text }) => VALUE_WORDS.has(text))
      const equals = part.findIndex(({ text }) => text === '=')
      if (key < 0 || equals < key) continue
      const [name] = names(part.slice(key + 1, equals).filter(({ node }, i, all) => node || !all[i + 1]?.node))
      if (name && name !== part.at(-1).text) this.add(made.level.names, name, { ...made, kind: 'value', name, at: part[key].start, types: typeNames(part, key + 1), value: part.slice(equals + 1) })
    }
  }

  /** A field of a Rust struct: `pub title: String`. */
  declareField(level, tokens) {
    const colon = tokens.findIndex(({ text }) => text === ':')
    if (colon > 0) this.add(level.names, tokens[colon - 1].text, { source: level.source, level, kind: 'value', name: tokens[colon - 1].text, types: typeNames(tokens, colon) })
  }

  /** `Fields { title, note: … }`: what a Rust type, or a kind of an `enum`, is made with. */
  declareLiteral(level, tokens, i) {
    const [before, type] = [tokens[i - 2]?.text, tokens[i - 1]]
    if (!named(type) || !/^[A-Z]/.test(type.text) || ['struct', 'enum', 'union', 'trait', 'impl', 'for', '->'].includes(before)) return
    const name = type.text === 'Self' ? enclosing(level, 'type')?.name : type.text
    for (const [field, colon, ...value] of level.source.split(tokens[i].node.tokens, true)) {
      if (named(field) && (!colon || colon.text === ':')) this.add(this.literals, `${name}.${field.text}`, { of: type.text === 'Self' ? name : pathTo(tokens, i - 1), level: tokens[i].node, value: colon ? value : [field] })
    }
  }

  /** `let Some(name) = …`, `if let Ok(a) = … && let (b, c) = … {`: the names in each pattern, and what they are read off. */
  declareLet(level, tokens) {
    const starts = tokens.flatMap(({ text }, i) => (text === 'let' ? [i] : []))
    for (const start of starts) {
      const equals = tokens.findIndex(({ text }, at) => at > start && text === '=')
      if (equals < 0) continue
      const asks = ['if', 'while', '&&'].includes(tokens[start - 1]?.text)
      // The names of an `if let` go with the block after it.
      const body = asks ? tokens.findIndex(({ node }, at) => at > equals && node?.kind === '{') : -1
      // The `else` of a `let … else`, not that of an `if`, which a block comes before.
      const stops = ({ text }, at) => at > equals && (at === body || (asks ? text === '&&' : text === 'else' && tokens[at - 1].node?.kind !== '{'))
      const ends = tokens.findIndex(stops)
      const colon = tokens.findIndex(({ text }, at) => at > start && at < equals && text === ':')
      this.declarePattern(level, tokens.slice(start + 1, colon < 0 ? equals : colon), {
        at: tokens[start].start,
        until: body < 0 ? level.end : tokens[body].end,
        level,
        value: tokens.slice(equals + 1, ends < 0 ? undefined : ends),
        types: colon < 0 ? [] : typeNames(tokens.slice(0, equals), colon),
      })
    }
  }

  /** `for (i, (label, mark)) in FILTERS.iter().enumerate() {`: the names in the pattern, for as long as the loop goes. */
  declareLoop(level, tokens) {
    const start = tokens.findIndex(({ text }) => text === 'for')
    const to = tokens.findIndex(({ text }, i) => i > start && text === 'in')
    const body = tokens.findIndex(({ node }, i) => i > to && node?.kind === '{')
    if (start < 0 || to < 0 || body < 0 || tokens[0].text === 'impl') return
    this.declarePattern(level, tokens.slice(start + 1, to), { at: tokens[start].start, until: tokens[body].end, level, value: tokens.slice(to + 1, body), types: [] })
  }

  /**
   * `.map(|(label, value)| …)`: what a closure is handed, by a call that hands on what it is called on; else its names say
   * nothing. One kept in a name, `let line = |text: &str| …`, is a function by that name.
   */
  declareClosures(level) {
    const { tokens, parent } = level
    const around = parent?.tokens ?? []
    const call = around.findIndex(({ node }) => node === level) - 1
    const handed = level.kind === '(' && HANDS_ON.has(around[call]?.text) && DOTS.has(around[call - 1]?.text) ? receiver(around, call - 1) : []
    for (let from = 0; from < tokens.length; from++) {
      if (tokens[from].text !== '|' || (from && !tokens[from - 1].text.match(/^(?:[,=]|=>|move|return)$/))) continue
      const to = tokens.findIndex(({ text }, i) => i > from && text === '|')
      if (to < 0) return
      const ends = tokens.findIndex(({ text }, i) => i > to && (text === ',' || text === ';'))
      const parts = level.source.split(tokens.slice(from + 1, to), true)
      const kept = tokens[from - 1]?.text === 'move' ? from - 2 : from - 1
      const name = tokens[kept]?.text === '=' && tokens.slice(Math.max(0, kept - 3), kept).some(({ text }) => text === 'let') ? tokens[kept - 1].text : undefined
      const made = name && {
        source: level.source, level, hidden: true, kind: 'function', name, types: [], value: tokens.slice(to + 1, ends < 0 ? undefined : ends),
        params: parts.map((part) => {
          const colon = part.findIndex(({ text }) => text === ':')
          return { name: (colon < 0 ? part : part.slice(0, colon)).at(-1).text, types: colon < 0 ? [] : typeNames(part, colon) }
        }),
      }
      if (made) this.add(level.names, `${name}()`, made)
      for (const [place, part] of parts.entries()) {
        const colon = part.findIndex(({ text }) => text === ':')
        this.declarePattern(level, colon < 0 ? part : part.slice(0, colon), {
          at: tokens[from].start, until: ends < 0 ? level.end : tokens[ends].start, level: parent, value: handed, types: colon < 0 ? [] : typeNames(part, colon),
          given: made && { of: made, param: made.params[place] },
        })
      }
      from = to
    }
  }

  /** The names in the patterns of a `match`. */
  declareArms(level) {
    const { tokens } = level
    const around = level.parent?.tokens ?? []
    const at = around.findIndex(({ node }) => node === level)
    const word = around.findLastIndex(({ text }, i) => i < at && text === 'match')
    if (level.kind !== '{' || word < 0 || around.slice(word, at).some(({ text, node }) => text === ';' || node?.kind === '{')) return
    let from = 0
    level.patterns = []
    tokens.forEach(({ text }, i) => {
      if (text !== '=>') return
      if (from >= i) return
      const comma = tokens.findIndex((token, j) => j > i && token.text === ',')
      const block = blockEnd(tokens, i + 1)
      const next = block ? block + (tokens[block]?.text === ',') : comma < 0 ? tokens.length : comma + 1
      level.patterns.push([from, i])
      this.declarePattern(level, tokens.slice(from, i), { at: tokens[from].start, until: tokens[next]?.start ?? level.end, level: level.parent, value: around.slice(word + 1, at), types: [] })
      from = next
    })
  }

  /** The names in a Rust pattern: what `Some(…)` and `Ok(…)` hold is what is matched, another's what its makers give it. */
  declarePattern(level, tokens, of) {
    const bind = (name, more) => this.add(level.names, name, { source: level.source, kind: 'value', name, ...of, ...more })
    const guard = tokens.findIndex(({ text }) => text === 'if')
    tokens.slice(0, guard < 0 ? undefined : guard).forEach((token, i, all) => {
      const next = all[i + 1]
      if (token.node?.kind === '(' && !named(all[i - 1])) {
        token.node.source.split(token.node.tokens, true).forEach((part, slot) => {
          const name = part.find((one) => named(one) && one.text !== 'mut' && one.text !== 'ref')
          if (name && /^[a-z_]/.test(name.text)) bind(name.text, { slot })
          else this.declarePattern(level, part, { ...of, ...inPair(of, slot) })
        })
      } else if (named(token) && /^[A-Z]/.test(token.text) && next?.node?.kind === '(') {
        const parts = next.node.source.split(next.node.tokens, true)
        if (WRAPS.has(token.text)) return this.declarePattern(level, next.node.tokens, of)
        const kindOf = all[i - 1]?.text === '::' ? kindName(level, all.slice(0, i - 1)) : undefined
        parts.forEach((part, place) => named(part.at(-1)) && /^[a-z]/.test(part.at(-1).text) && bind(part.at(-1).text, { value: undefined, held: { by: token.text, of: kindOf, place } }))
      } else if (named(token) && /^[A-Z]/.test(token.text) && next?.node?.kind === '{') {
        for (const part of next.node.source.split(next.node.tokens, true)) {
          if (named(part[0]) && named(part.at(-1))) bind(part.at(-1).text, { value: undefined, held: { field: `${token.text}.${part[0].text}`, of: pathTo(all, i) } })
        }
      } else if (named(token) && /^[a-z]/.test(token.text) && !['mut', 'ref', 'true', 'false'].includes(token.text) && all[i - 1]?.text !== '::' && next?.text !== '::') bind(token.text)
      return undefined
    })
  }

  declareAssignment(level, tokens) {
    const equals = tokens.findIndex(({ text }) => text === '=')
    const at = equals - (tokens[equals - 1]?.text === '+' ? 2 : 1)
    if (at < 0 || !named(tokens[at])) return
    const on = DOTS.has(tokens[at - 1]?.text) ? receiver(tokens, at - 1) : undefined
    this.add(this.assignments, tokens[at].text, { source: level.source, level, name: tokens[at].text, at: tokens[at].start, on, value: tokens.slice(equals + 1) })
  }

  /** `lines.push("…")`: one more value of `lines`. */
  declareAdded(level, node, on) {
    const name = on.at(-1)
    if (!named(name)) return
    for (const value of itemsOf(node)) {
      this.add(this.assignments, name.text, { source: level.source, level: node, name: name.text, at: name.start, on: on.length > 1 ? on.slice(0, -2) : undefined, value })
    }
  }

  /** The parameters of a function or a type: what a call names each by, what it is called inside, and what it is when left out. */
  params(node) {
    return itemsOf(node).filter((tokens) => tokens.at(-1).text !== 'self').map((tokens) => {
      const colon = tokens.findIndex(({ text }) => text === ':')
      const equals = tokens.findIndex(({ text }) => text === '=')
      const name = tokens[colon - 1]?.text
      const label = this.language === 'swift' && named(tokens[colon - 2]) && tokens[colon - 3]?.text !== '@' ? tokens[colon - 2].text : name
      return { name, label: label === '_' ? undefined : label, types: typeNames(tokens, colon), parts: partNames(tokens, colon), value: equals < 0 ? undefined : tokens.slice(equals + 1) }
    }).filter(({ name }) => name !== 'self')
  }

  /**
   * What a name stands for where it stands: `{ of, param }`, `{ values }`, a member of the type around it (`{ type }`), or
   * what a loop or a call hands the block it is in (`{ scope, tokens, slot }`). Undefined for one it can't tell.
   */
  find({ level, made }, name, place) {
    for (let at = level, inside = made; at; at = at.parent) {
      const given = param(inside, name)
      if (given) return given
      const type = at.role?.type
      if (type && this.members(type, name).length) return { type }
      const values = nearest(at.names.get(name), place)
      if (values) return values[0].given ?? { values }
      const own = param(at.role?.function, name)
      if (own) return own
      const handed = handedTo(at, name)
      if (handed) return handed
      inside = at.role?.inside
    }
    const elsewhere = this.language === 'rust' ? this.meant(this.constants, [name], level.source) : (this.constants.get(name) ?? []).filter(({ hidden }) => !hidden)
    return elsewhere.length === 1 ? { values: elsewhere } : undefined
  }

  /** The module a path written in a Rust `source` leads to, with the name at its end: `['host', 'store', 'Bot']` for `crate::store::Bot`. */
  leadsTo(source, path) {
    const up = path.findIndex((word) => word !== 'super')
    const [first, ...rest] = path
    if (up > 0) return [...source.module.slice(0, -up), ...path.slice(up)]
    if (first === 'crate') return [source.module[0], ...rest]
    if (first === 'self') return [...source.module, ...rest]
    // `tasks::Task`, after `use super::tasks;`.
    const used = source.uses.get(first)
    if (used && used[0] !== first) return this.leadsTo(source, [...used, ...rest])
    const crate = first.startsWith(CRATE) && this.sources.find(({ module }) => module[0]?.startsWith(first.slice(CRATE.length)))
    return crate ? [crate.module[0], ...rest] : [...source.module, ...path]
  }

  /**
   * What a name, or a path to one, means in a Rust `source`, of the definitions of that name in `map` that `fits` takes: the
   * file's own, else what its `use` lines, the path, and what the files on the way take in turn lead to.
   */
  meant(map, path, source, fits = () => true, asked = new Set()) {
    // Modules can take all of each other.
    const question = `${source.file} ${path.join('::')}`
    if (asked.has(question)) return []
    asked.add(question)
    if (path.length > 1) {
      const to = this.leadsTo(source, path)
      const file = this.modules.get(to.slice(0, -1).join('::'))
      return file ? this.meant(map, to.slice(-1), file, fits, asked) : []
    }
    const own = (map.get(path[0]) ?? []).filter((one) => one.source === source && fits(one))
    if (own.length) return own
    const used = source.uses.get(path[0])
    if (used) return used.length > 1 ? this.meant(map, used, source, fits, asked) : []
    return source.globs.flatMap((glob) => this.meant(map, [...glob, path[0]], source, fits, asked))
  }

  /** Which part of a Swift tuple `on.name` is, by the names in the type written beside `on`: 1 for `result.text` of a `(ok: Bool, text: String)`. */
  partOf(scope, on, name) {
    const found = this.language === 'swift' && on.length === 1 ? this.find(scope, on[0].text, on[0].start) : undefined
    if (found?.tokens?.length) return this.partOf(found.scope, found.tokens, name)
    const made = found?.param ? [found] : (found?.values ?? (found?.type ? this.members(found.type, on[0].text) : []))
    return Math.max(-1, ...made.map((one) => ((one.param ?? one).parts ?? []).indexOf(name)))
  }

  /** What `name` is on a type, on its extensions and on its kinds: values, and parameters as `{ of, param }`. */
  members(type, name) {
    const same = this.language === 'rust' ? (one) => this.base(one) === this.base(type) : (one) => one.source === type.source || one.extends || type.extends
    const parts = (this.types.get(type.name) ?? []).filter(same)
    const kinds = (this.kinds.get(type.name) ?? []).filter((one) => one.name !== type.name)
    return [
      ...[...parts, ...kinds].flatMap((part) => [...(part.block?.names.get(name) ?? []), param(part, name)].filter(Boolean)),
      ...(this.extensions.get(name) ?? []).filter(({ owner }) => owner === type.name),
    ]
  }

  /** The type of ours that a type written in `source` is, or holds: `Task` for `Task?` and for `List<Task>`. */
  typeNamed(names, source) {
    // What a `Result` holds comes before its error.
    const held = names[0] === 'Result' ? names.slice(1) : names.toReversed()
    return [names[0], ...held].map((name = '') => {
      if (this.language === 'rust') return this.meant(this.types, name.split('::'), source, (one) => !one.extends)[0]
      const [last, of] = name.split('.').toReversed()
      // One inside another type goes by `Outer.Inner` in other files.
      const ones = this.types.get(last)?.filter((one) => !one.extends && (of ? one.owner === of : !one.owner || one.source === source)) ?? []
      const near = ones.filter((one) => one.source === source || (!one.hidden && source.takes(last, one.source)))
      const known = ones.length > 1 ? near : ones
      return known.length > 1 ? known.find((one) => one.source === source) : known[0]
    }).find(Boolean)
  }

  /** The type itself, for more of it: `struct Task` for `impl Task`. */
  base(type) {
    if (!type?.extends) return type
    type.base ??= [this.typeNamed([type.name], type.source) ?? type]
    return type.base[0]
  }

  /** Whether a function or a type is one of a type's: in Rust, where others may have that name too, of that very one, or of what is made for its trait. */
  belongs(one, type) {
    if (this.language !== 'rust') return one.owner === type.name
    const base = (name) => this.typeNamed([name], one.source)
    return (one.owner === type.name && base(one.owner) === this.base(type)) || (one.trait === type.name && base(one.trait) === this.base(type))
  }

  /** The type of ours an expression has, or holds, as far as what is written tells; with a `slot`, one part of its pairs. */
  typeOf(scope, tokens, slot) {
    if (tokens[0]?.text === CHOICE[this.language]) {
      const arms = tokens.find(({ node }, i) => i && node?.kind === '{')?.node
      return arms && armsOf(arms).map((value) => this.typeOf({ level: arms }, value, slot)).find(Boolean)
    }
    const { node, name, at, types, args, block, on } = lastStep(tokens)
    if (name === 'zip' && args && slot === 1) return this.typeOf({ level: args }, args.tokens)
    if (node?.kind === '(') return this.typeOf({ level: node }, node.tokens)
    if (!name) return undefined
    if (SELF.has(name)) return this.base(enclosing(scope.level, 'type'))
    if (types) return this.typeNamed([name, ...types], scope.level.source)
    if (args || block) {
      if (block && (HANDS_ON.has(name) || GIVES_BLOCK.has(name))) return this.typeOf({ level: block }, lastSaid(block))
      // `level.map(HeldLevel.init)`.
      if (args && HANDS_ON.has(name)) return this.typeOf({ level: args }, args.tokens)
      const made = this.resolve({ level: scope.level, made: scope.made, name, on, node: args }).filter(({ kind }) => kind)
      if (made.length) {
        const [type, ...others] = new Set(made.map((one) => (one.kind === 'type' ? one : this.typeNamed(one.makes ? [one.owner] : one.types, one.source))))
        return others.length ? undefined : type
      }
      if (!on) return args && this.typeOf({ level: args }, itemsOf(args)[0] ?? [])
      // A library's function of a list or a state gives what that holds.
      return this.typeOf(scope, on)
    }
    if (!on) return this.typeFound(this.find(scope, name, at), name)
    const path = this.pathOf(on)
    const there = path && this.typeNamed([[...path, name].join('::')], scope.level.source)
    if (there) return there
    const owner = this.ownerOf(scope, on)
    // `Card.Family` names the type inside, `card.family` a value.
    return owner && (this.typeFound({ type: owner }, name) ?? this.typeNamed([`${owner.name}.${name}`], owner.source) ?? owner)
  }

  /** The words of a Rust path, `chat::tasks` before `::Task`; undefined for anything else a member is read off. */
  pathOf(on) {
    const is = this.language === 'rust' && on?.length && on.every((token, i) => (i % 2 ? token.text === '::' : named(token)))
    return is ? on.filter((_, i) => i % 2 === 0).map(({ text }) => text) : undefined
  }

  /** The type `on.member` is read off: one named by itself, or what `on` is. */
  ownerOf(scope, on) {
    return (on.length === 1 && !SELF.has(on[0].text) && this.typeNamed([on[0].text], scope.level.source)) || this.typeOf(scope, on)
  }

  typeFound(found, name) {
    if (!found) return undefined
    if (found.param) return this.typeNamed(found.param.types, found.of.source)
    if (found.tokens) return this.typeOf(found.scope, found.tokens, found.slot)
    const made = found.values ?? this.members(found.type, name)
    return made.map((one) => (one.param ? this.typeFound(one) : this.typeMade(one))).find(Boolean)
  }

  /** The type of a value: written beside it, or what it starts as. */
  typeMade(made) {
    made.type ??= {}
    return this.meanings.of(made.type, () => [this.typeNamed(made.types, made.source) ?? this.typeHeld(made) ?? (made.value && this.typeOf({ level: made.level }, made.value, made.slot))].filter(Boolean))[0]
  }

  /** The type of what a kind of a Rust `enum` holds at a place: `Confirm` for the `c` of `Overlay::Confirm(c)`. */
  typeHeld({ source, held }) {
    const kind = held?.of && this.typeNamed([held.of], source)?.entries.find(({ name }) => name === held.by)
    const type = kind && itemsOf(kind.node)[held.place]
    return type && this.typeNamed(typeWords(type), kind.level.source)
  }

  /** What a call means: the functions or the type of that name it can reach, or the parameter it calls, `{ of, param }`. */
  resolve(call) {
    call.meant ??= {}
    return this.meanings.of(call.meant, () => this.meaning(call))
  }

  /** `sure`: only what its path or the type it is called on tells. */
  meaning({ level, made, name, on, sure }) {
    const functions = this.functions.get(name) ?? []
    const types = (this.types.get(name) ?? []).filter((type) => !type.extends)
    const own = on?.length === 1 && SELF.has(on[0].text)
    const free = (one) => !one.owner
    if (on && !own) {
      const path = this.pathOf(on)
      const inModule = path ? this.meant(this.functions, [...path, name], level.source, free) : []
      if (inModule.length) return inModule
      const owner = functions.length || types.length ? this.ownerOf({ level, made }, on) : undefined
      const mine = owner ? [...functions, ...types].filter((one) => this.belongs(one, owner)) : []
      if (mine.length || sure) return mine
      // The only one there is, unless it belongs to another type of ours.
      return functions.length === 1 && functions[0].owner && !(owner && this.typeNamed([functions[0].owner], functions[0].source)) ? functions : []
    }
    for (let at = level, inside = made; at && !own; at = at.parent) {
      const given = param(inside, name) ?? param(at.role?.function, name)
      if (given) return [given]
      const here = at.names.get(`${name}()`)
      if (here) return here
      inside = at.role?.inside
    }
    for (let type = enclosing(level, 'type'); type; type = enclosing(type.level, 'type')) {
      const members = functions.filter((one) => !one.makes && this.belongs(one, type))
      if (members.length) return members
    }
    if (this.language === 'rust') return [...this.meant(this.functions, [name], level.source, free), ...this.meant(this.types, [name], level.source, (one) => !one.extends)]
    const makes = [...types, ...functions.filter((one) => one.makes)]
    const near = makes.filter(({ source }) => source === level.source)
    if (near.length) return near
    return [...functions.filter(({ owner, hidden }) => !hidden && !owner), ...makes.filter((one) => !one.hidden && !(one.makes ? enclosing(one.level, 'type') : one)?.owner)]
  }

  /** The calls of a function, or of a type's constructor, an `enum`'s entries included. */
  callers(made) {
    const calls = new Set([made.name, ...(this.aliases.get(made.name) ?? [])]).values().flatMap((name) => this.calls.get(name) ?? [])
    return [...(made.entries ?? []), ...calls.filter((call) => this.resolve(call).includes(made))]
  }
}

/** Those of a level's values of one name that it means at `place`: a Rust `let` hides the ones above it, a loop's name goes with it. */
function nearest(values, place) {
  if (!place || values?.[0].source.language !== 'rust') return values
  const above = values.filter(({ at, until = Infinity, value }) => at < place && place < until && !(value?.length && value[0].start <= place && place < value.at(-1).end))
  const meant = above.length ? above.slice(-1) : values.filter(({ until }) => !until)
  return meant.length ? meant : undefined
}

/** The `enum` a kind is named by in Rust: `Act` of `Act::Agent(id)`, `Self` as what it stands for. */
export function kindName(level, on) {
  const name = on?.at(-1)?.text
  return name === 'Self' ? enclosing(level, 'type')?.name : name
}

/** The Rust path that ends at a token: `thread_reply::Answer`. */
function pathTo(tokens, i) {
  const last = tokens[i].text
  return tokens[i - 1]?.text === '::' && named(tokens[i - 2]) ? `${pathTo(tokens, i - 2)}::${last}` : last
}

/** What a pattern within a pair is read off: of `(i, (label, mark))` what `enumerate()` counts or `zip(…)` takes, nothing it can tell of another. */
function inPair({ value }, slot) {
  const { name, on, args } = value?.length ? lastStep(value) : {}
  if (name === 'zip' && args && slot === 1) return { level: args, value: args.tokens, slot: undefined }
  return { value: name === 'enumerate' && slot === 1 ? on : [], slot: undefined }
}

/** The parameter of that name of a function or a type. */
function param(of, name) {
  const found = of?.params?.find((one) => one.name === name)
  return found && { of, param: found }
}

/** Whether what a level defines is a function's own: only the code around it can call it. */
function local(level) {
  for (let at = level; at && !at.role?.type; at = at.parent) if (at.role?.function) return true
  return false
}

/** The nearest `type` or `function` a level is in. */
export function enclosing(level, kind) {
  for (let node = level; node; node = node.parent) if (node.role?.[kind]) return node.role[kind]
  return undefined
}

/** The names in the type written after a colon or an arrow: `List` and `Task` of `: List<Task>?`, `Bot.State` and `store::Bot` as one. */
function typeNames(tokens, at) {
  const from = tokens.findIndex(({ text }, i) => i >= at && (text === ':' || text === '->'))
  if (from < 0 || tokens.slice(at, from).some(({ text }) => text === '=' || text === '{')) return []
  const to = tokens.findIndex(({ text }, i) => i > from && ['=', '{', 'by', 'where'].includes(text))
  return typeWords(tokens.slice(from + 1, to < 0 ? undefined : to))
}

/** The names a type is written with, each with the path before it. */
const typeWords = (list) => list.flatMap((token, i) => {
  if (token.node) return typeWords(token.node.tokens ?? [])
  if (!named(token) || list[i + 1]?.text === '.' || list[i + 1]?.text === '::') return []
  let name = token.text
  for (let from = i; list[from - 1]?.text === '.' || list[from - 1]?.text === '::'; from -= 2) name = `${list[from - 2]?.text}${list[from - 1].text}${name}`
  return [name, ...(token.types ?? [])]
}).filter((name) => !['some', 'any', 'static'].includes(name))

/** The names of a Swift tuple's parts, or of each in a list, in the type written after a colon: `ok` and `text` of `: (ok: Bool, text: String)?`. */
function partNames(tokens, at) {
  const colon = tokens.findIndex(({ text }, i) => i >= at && text === ':')
  const written = colon < 0 ? undefined : tokens[colon + 1]?.node
  const tuple = written?.kind === '[' ? written.tokens?.[0]?.node : written
  return tuple?.kind === '(' ? itemsOf(tuple).map(([name, mark]) => (mark?.text === ':' ? name.text : undefined)) : []
}

/** The names a pattern gives: `(a, b)`, `index, name`, `Some(a)`. */
export function names(tokens) {
  const node = tokens.at(-1)?.node
  const list = node ? itemsOf(node) : tokens.reduce((parts, token) => (token.text === ',' ? parts.push([]) : parts.at(-1).push(token), parts), [[]])
  return list.map((part) => part.find((token) => named(token) && token.text !== 'mut')?.text).filter(Boolean)
}

/** What a loop or a call hands the block at `level` under this name. */
function handedTo(level, name) {
  const loop = level.statement?.findIndex(({ text }) => text === 'for') ?? -1
  const to = level.statement?.findIndex(({ node }) => node === level) ?? -1
  if (loop >= 0 && to > loop + 1 && !level.statement.slice(loop, to).some(({ node }) => node?.kind === '{')) {
    const { node } = level.statement[loop + 1]
    const inner = node?.kind === '(' && level.source.language === 'kotlin' ? node : undefined
    const words = inner ? inner.tokens : level.statement.slice(loop + 1, to)
    const part = words.findIndex(({ text }) => text === 'in')
    const place = names(words.slice(0, part)).indexOf(name)
    if (place >= 0) return { scope: { level: inner ?? level.parent }, tokens: words.slice(part + 1), slot: words[0].node ? place : undefined }
  }
  if (level.kind !== '{' || !level.parent) return undefined
  const around = level.parent.tokens
  const swift = level.source.language === 'swift'
  const at = around.findIndex(({ node }) => node === level)
  const opens = level.tokens.findIndex(({ text }) => text === (swift ? 'in' : '->'))
  const takes = opens > 0 && opens < 8 ? names(level.tokens.slice(0, opens)) : ['it', '$0']
  const place = takes.indexOf(name)
  if (place < 0) return undefined
  const args = around[at - 1]?.node?.kind === '(' ? around[at - 1].node : undefined
  const call = at - (args ? 2 : 1)
  if (around[call]?.text === 'when') return undefined
  const slot = opens > 0 && level.tokens[0].node ? place : undefined
  if (EACH.has(around[call]?.text) && args) return { scope: { level: args }, tokens: itemsOf(args)[0] ?? [], slot }
  if (!DOTS.has(around[call - 1]?.text)) return name === 'it' && opens < 0 ? undefined : { scope: { level }, tokens: [] } // `row { Text(it) }` means the `it` around it.
  if (!HANDS_ON.has(around[call]?.text)) return { scope: { level }, tokens: [] }
  return { scope: { level: level.parent }, tokens: receiver(around, call - 1), slot }
}

/** The last expression of a block. */
export function lastSaid(block) {
  const opens = block.tokens.findIndex(({ text }) => text === (block.source.language === 'swift' ? 'in' : '->'))
  const last = block.source.split(block.tokens.slice(opens + 1)).at(-1) ?? []
  if (block.source.language === 'rust' && last[0]?.text === 'if') return last
  return last.some(({ text }) => VALUE_WORDS.has(text) || text === '=') ? [] : last
}

/** The value of each arm of a `when`, `switch` or `match`. */
export function armsOf({ source, tokens }) {
  const swift = source.language === 'swift'
  const starts = tokens.flatMap(({ text, fresh }, i) => ((swift ? (text === 'case' || text === 'default') && (!i || fresh) : text === '->' || text === '=>') ? [i] : []))
  return starts.map((start, i) => {
    const from = swift ? tokens.findIndex(({ text }, at) => at > start && text === ':') + 1 : start + 1
    return (swift ? source.split(tokens.slice(from, starts[i + 1])).at(-1) : tokens[from]?.node?.kind === '{' ? [tokens[from]] : source.split(tokens.slice(from))[0]) ?? []
  })
}

/** An expression without what says that it is there: `name!!`, `name?`. */
export const unmarked = (tokens) => tokens.slice(0, tokens.findLastIndex(({ text }, i) => !i || !['!', '!!', '?'].includes(text)) + 1)

/** The last step of a chain such as `a.b(c) { d }`: a `node` by itself, else its `name` and what it is read or called `on`, which is a `path` before `::`. */
export function lastStep(chain) {
  const tokens = unmarked(chain)
  let end = tokens.length
  if (end === 1 && tokens[0].node) return { node: tokens[0].node }
  // One of a list says what the list does.
  if (tokens[end - 1]?.node?.kind === '[') return lastStep(tokens.slice(0, end - 1))
  const block = tokens[end - 1]?.node?.kind === '{' ? tokens[--end].node : undefined
  const args = tokens[end - 1]?.node?.kind === '(' ? tokens[--end].node : undefined
  const macro = args && tokens[end - 1]?.text === '!' ? tokens[--end].text : ''
  const step = tokens[end - 1]
  if (!named(step)) return {}
  const dot = tokens[end - 2]?.text
  return { name: step.text + macro, at: step.start, types: step.types, args, block, on: DOTS.has(dot) ? tokens.slice(0, end - 2) : undefined, path: dot === '::' }
}

/** An argument without the name it is given by. */
export const unlabelled = (source, tokens) => (named(tokens[0]) && tokens[1]?.text === (source.language === 'kotlin' ? '=' : ':') ? tokens.slice(2) : tokens)

/** What a call gives for `param`, by its name or its place, or undefined. */
export function argument({ node }, params, param) {
  const { source } = node
  const given = itemsOf(node)
  const label = (tokens) => (unlabelled(source, tokens) === tokens ? undefined : tokens[0].text)
  if (source.language !== 'swift') {
    const byPlace = given[params.indexOf(param)]
    return given.find((tokens) => label(tokens) === param.name)?.slice(2) ?? (byPlace && label(byPlace) === undefined ? byPlace : undefined)
  }
  if (param.label) return given.find((tokens) => label(tokens) === param.label)?.slice(2)
  return given.filter((tokens) => label(tokens) === undefined)[params.filter((one) => !one.label).indexOf(param)]
}
