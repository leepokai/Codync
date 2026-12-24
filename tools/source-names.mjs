// What the names in an app's Kotlin, Swift or Rust sources stand for: the functions, types and values they define, and
// which of them a name or a call means where it stands. Read without a compiler (`source-tree.mjs`), so it knows names
// and the types written beside them; where a name could mean two things it says nothing.
import { dirname } from 'node:path'
import { itemsOf, named, receiver, Source } from './source-tree.mjs'

const TYPE_WORDS = new Set(['class', 'struct', 'enum', 'extension', 'object', 'interface', 'protocol', 'actor', 'impl', 'trait'])
const FUNCTION_WORDS = new Set(['fun', 'func', 'fn', 'init'])
export const VALUE_WORDS = new Set(['val', 'var', 'let', 'const', 'static'])
const DEFINING = new Set([...TYPE_WORDS, ...FUNCTION_WORDS, ...VALUE_WORDS])
const CONDITIONS = new Set(['if', 'guard', 'while', 'else', '}'])
const DOTS = new Set(['.', '?.', '::'])
const SELF = new Set(['self', 'this', 'Self'])
/** The kinds of a Rust `enum` that only say whether there is a thing. */
const WRAPS = new Set(['Some', 'Ok', 'Err'])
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
    /** The type a name means in a file, where several have that name. */
    this.near = new Map()
    this.sources = (language === 'rust' ? untested(files) : files).map(({ file, text }) => new Source(file, text, language))
    for (const { root } of this.sources) this.index(root)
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
      return this.add(this.calls, at.text + '!'.repeat(macro), { source, node, level, name: at.text, on })
    })
    level.children.forEach((child) => this.index(child))
  }

  declare(level, tokens) {
    if (this.language === 'swift') this.declareBound(level, tokens)
    if (this.language === 'rust') this.declareLoop(level, tokens)
    if (this.language === 'rust' && level.role?.type?.fields) return this.declareField(level, tokens)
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

  declareFunction(made, tokens, key) {
    const open = tokens.findIndex(({ node }, i) => i > key && node?.kind === '(')
    if (open < 0) return
    const type = enclosing(made.level, 'type')
    const makes = tokens[key].text === 'init'
    const equals = this.language === 'kotlin' ? tokens.findIndex(({ text }, i) => i > open && text === '=') : -1
    const name = makes ? type?.name : tokens[open - 1].text
    const of = tokens[open - 2]?.text === '.' ? tokens[open - 3]?.text : undefined
    Object.assign(made, { kind: 'function', name, makes, owner: of ?? type?.name, params: this.params(tokens[open].node), types: typeNames(tokens, open + 1) })
    if (equals < 0) made.block = tokens.find(({ node }, i) => i > open && node?.kind === '{')?.node
    else made.value = tokens.slice(equals + 1)
    if (!local(made.level)) this.add(this.functions, name, made)
    this.add(made.level.names, `${name}()`, made)
    if (made.block) made.block.role = { function: made }
    else for (const { node } of tokens.slice(open + 1)) if (node) node.role ??= { inside: made }
  }

  declareType(made, tokens, key) {
    let at = key + 1
    if (!named(tokens[at])) return
    while (tokens[at + 1]?.text === '.') at += 2
    const word = tokens[key].text
    const block = tokens.find(({ node }, i) => i > at && node?.kind === '{')?.node
    const params = this.language === 'kotlin' && tokens.find(({ node }, i) => node?.kind === '(' && (i === at + 1 || (i > at && tokens[i - 1].text === 'constructor')))
    Object.assign(made, {
      kind: 'type',
      name: tokens[at].text,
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
    Object.assign(made, { kind: 'value', name: tokens[at]?.text, owner, at: tokens[key].start, types: typeNames(tokens, at + 1) })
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
      if (named(field) && (!colon || colon.text === ':')) this.add(this.literals, `${name}.${field.text}`, { level: tokens[i].node, value: colon ? value : [field] })
    }
  }

  /** `let Some(name) = …`, `if let Ok(a) = … && let (b, c) = … {`: the names in each pattern, and what they are read off. */
  declareLet(level, tokens) {
    const starts = tokens.flatMap(({ text }, i) => (text === 'let' ? [i] : []))
    for (const start of starts) {
      const equals = tokens.findIndex(({ text }, at) => at > start && text === '=')
      if (equals < 0) continue
      // The `else` of a `let … else`, not that of an `if`, which a block comes before.
      const stops = (token, at) => at > equals && ((token.text === 'else' && tokens[at - 1].node?.kind !== '{') || (tokens[0].text !== 'let' && token.text === '&&'))
      const ends = tokens.findIndex(stops)
      const value = tokens.slice(equals + 1, ends < 0 ? undefined : ends)
      const body = tokens[0].text === 'let' ? -1 : value.findLastIndex(({ node }) => node?.kind === '{')
      const colon = tokens.findIndex(({ text }, at) => at > start && at < equals && text === ':')
      this.declarePattern(level, tokens.slice(start + 1, colon < 0 ? equals : colon), {
        at: tokens[start].start, level, value: body < 0 ? value : value.slice(0, body), types: colon < 0 ? [] : typeNames(tokens.slice(0, equals), colon),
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

  /** `.map(|(label, value)| …)`: what a closure is handed, by a call that hands on what it is called on; else its names say nothing. */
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
      for (const part of level.source.split(tokens.slice(from + 1, to), true)) {
        const colon = part.findIndex(({ text }) => text === ':')
        this.declarePattern(level, colon < 0 ? part : part.slice(0, colon), {
          at: tokens[from].start, until: ends < 0 ? level.end : tokens[ends].start, level: parent, value: handed, types: colon < 0 ? [] : typeNames(part, colon),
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
    tokens.forEach(({ text }, i) => {
      if (text !== '=>') return
      this.declarePattern(level, tokens.slice(from, i), { level: level.parent, value: around.slice(word + 1, at), types: [] })
      const comma = tokens.findIndex((token, j) => j > i && token.text === ',')
      from = tokens[i + 1]?.node?.kind === '{' ? i + 2 + (tokens[i + 2]?.text === ',') : comma < 0 ? tokens.length : comma + 1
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
          if (named(part[0]) && named(part.at(-1))) bind(part.at(-1).text, { value: undefined, held: { field: `${token.text}.${part[0].text}` } })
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
      return { name, label: label === '_' ? undefined : label, types: typeNames(tokens, colon), value: equals < 0 ? undefined : tokens.slice(equals + 1) }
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
      if (values) return { values }
      const own = param(at.role?.function, name)
      if (own) return own
      const handed = handedTo(at, name)
      if (handed) return handed
      inside = at.role?.inside
    }
    const elsewhere = this.sources.flatMap(({ root }) => root.names.get(name) ?? []).filter(({ hidden }) => !hidden)
    return elsewhere.length === 1 ? { values: elsewhere } : undefined
  }

  /** What `name` is on a type, on its extensions and on its kinds: values, and parameters as `{ of, param }`. */
  members(type, name) {
    const parts = (this.types.get(type.name) ?? []).filter((one) => one.source === type.source || one.extends || type.extends)
    const kinds = (this.kinds.get(type.name) ?? []).filter((one) => one.name !== type.name)
    return [
      ...[...parts, ...kinds].flatMap((part) => [...(part.block?.names.get(name) ?? []), param(part, name)].filter(Boolean)),
      ...(this.extensions.get(name) ?? []).filter(({ owner }) => owner === type.name),
    ]
  }

  /** The type of ours that a type written in `source` is, or holds: `Task` for `Task?` and for `List<Task>`. */
  typeNamed(names, source) {
    return [names[0], ...names.toReversed()].map((name = '') => {
      const [last, of] = name.split('.').toReversed()
      // One inside another type goes by `Outer.Inner` in other files.
      const ones = this.types.get(last)?.filter((one) => !one.extends && (of ? one.owner === of : !one.owner || one.source === source)) ?? []
      return ones.length > 1 ? this.closest(last, ones, source) : ones[0]
    }).find(Boolean)
  }

  /** Of several types of one name, the one `source` has or, by its `use` lines, takes from another file. */
  closest(name, ones, source) {
    const key = `${source.file}:${name}`
    if (!this.near.has(key)) {
      const taken = ones.map((one) => source.imports(name, one.source))
      this.near.set(key, ones.find((one) => one.source === source) ?? ones[taken.indexOf(Math.max(...taken))])
    }
    return this.near.get(key)
  }

  /** The type of ours an expression has, or holds, as far as what is written tells. */
  typeOf(scope, tokens) {
    const { node, name, at, types, args, block, on } = lastStep(tokens)
    if (node?.kind === '(') return this.typeOf({ level: node }, node.tokens)
    if (!name) return undefined
    if (SELF.has(name)) return enclosing(scope.level, 'type')
    if (types) return this.typeNamed([name, ...types], scope.level.source)
    if (args || block) {
      if (block && (HANDS_ON.has(name) || GIVES_BLOCK.has(name))) return this.typeOf({ level: block }, lastSaid(block))
      // `level.map(HeldLevel.init)`.
      if (args && HANDS_ON.has(name)) return this.typeOf({ level: args }, args.tokens)
      const [made] = this.resolve({ level: scope.level, made: scope.made, name, on, node: args })
      if (made?.kind === 'type') return made
      if (made?.kind === 'function') return this.typeNamed(made.makes ? [made.owner] : made.types, made.source)
      if (!on) return args && this.typeOf({ level: args }, itemsOf(args)[0] ?? [])
      // A library's function of a list or a state gives what that holds.
      return this.typeOf(scope, on)
    }
    if (!on) return this.typeFound(this.find(scope, name, at), name)
    const owner = this.ownerOf(scope, on)
    // `Card.Family` names the type inside, `card.family` a value.
    return owner && (this.typeFound({ type: owner }, name) ?? this.typeNamed([`${owner.name}.${name}`], owner.source) ?? owner)
  }

  /** The type `on.member` is read off: one named by itself, or what `on` is. */
  ownerOf(scope, on) {
    return (on.length === 1 && this.typeNamed([on[0].text], scope.level.source)) || this.typeOf(scope, on)
  }

  typeFound(found, name) {
    if (!found) return undefined
    if (found.param) return this.typeNamed(found.param.types, found.of.source)
    if (found.tokens) return this.typeOf(found.scope, found.tokens)
    const made = found.values ?? this.members(found.type, name)
    return made.map((one) => (one.param ? this.typeFound(one) : this.typeMade(one))).find(Boolean)
  }

  /** The type of a value: written beside it, or what it starts as. */
  typeMade(made) {
    if (!('type' in made)) {
      made.type = undefined // Asked again on the way: a name that leads back to itself.
      made.type = this.typeNamed(made.types, made.source) ?? this.typeHeld(made) ?? (made.value && this.typeOf({ level: made.level }, made.value))
    }
    return made.type
  }

  /** The type of what a kind of a Rust `enum` holds at a place: `Confirm` for the `c` of `Overlay::Confirm(c)`. */
  typeHeld({ source, held }) {
    const kind = held?.of && this.typeNamed([held.of], source)?.entries.find(({ name }) => name === held.by)
    const type = kind && itemsOf(kind.node)[held.place]
    return type && this.typeNamed(typeWords(type), kind.level.source)
  }

  /** What a call means: the functions or the type of that name it can reach, or the parameter it calls, `{ of, param }`. */
  resolve(call) {
    if (!call.meant) {
      call.meant = []
      call.meant = this.meaning(call)
    }
    return call.meant
  }

  meaning({ level, made, name, on }) {
    const functions = this.functions.get(name) ?? []
    const types = (this.types.get(name) ?? []).filter((type) => !type.extends)
    const own = on?.length === 1 && SELF.has(on[0].text)
    if (on && !own) {
      const inModule = functions.filter((one) => !one.owner && one.source.module === on.at(-1)?.text)
      if (inModule.length) return inModule
      const owner = functions.length || types.length ? this.ownerOf({ level, made }, on) : undefined
      const mine = owner ? [...functions, ...types].filter((one) => one.owner === owner.name) : []
      if (mine.length) return mine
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
      const members = functions.filter(({ owner, makes }) => owner === type.name && !makes)
      if (members.length) return members
    }
    const makes = [...types, ...functions.filter((one) => one.makes)]
    const near = makes.filter(({ source }) => source === level.source)
    if (near.length) return near
    return [...functions.filter(({ owner, hidden, source }) => !hidden && !owner && level.source.knows(name, source)), ...makes.filter((one) => !one.hidden && !(one.makes ? enclosing(one.level, 'type') : one)?.owner)]
  }

  /** The calls of a function, or of a type's constructor, an `enum`'s entries included. */
  callers(made) {
    return [...(made.entries ?? []), ...(this.calls.get(made.name) ?? []).filter((call) => this.resolve(call).includes(made))]
  }
}

/** Those of a level's values of one name that it means at `place`: a Rust `let` hides the ones above it, a loop's name goes with it. */
function nearest(values, place) {
  if (!place || values?.[0].source.language !== 'rust') return values
  const above = values.filter(({ at, until = Infinity, value }) => at < place && place < until && !(value?.length && value[0].start <= place && place < value.at(-1).end))
  return above.length ? above.slice(-1) : values.filter(({ until }) => !until || place < until)
}

/** The `enum` a kind is named by in Rust: `Act` of `Act::Agent(id)`, `Self` as what it stands for. */
export function kindName(level, on) {
  const name = on?.at(-1)?.text
  return name === 'Self' ? enclosing(level, 'type')?.name : name
}

/** What a pattern within a pair is read off: of `(i, (label, mark))` what `enumerate()` counts, nothing it can tell of another. */
function inPair({ value }, slot) {
  const { name, on } = value?.length ? lastStep(value) : {}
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

/** The names in the type written after a colon or an arrow: `List` and `Task` of `: List<Task>?`, `Bot.State` as one. */
function typeNames(tokens, at) {
  const from = tokens.findIndex(({ text }, i) => i >= at && (text === ':' || text === '->'))
  if (from < 0 || tokens.slice(at, from).some(({ text }) => text === '=' || text === '{')) return []
  const to = tokens.findIndex(({ text }, i) => i > from && ['=', '{', 'by', 'where'].includes(text))
  return typeWords(tokens.slice(from + 1, to < 0 ? undefined : to))
}

/** The names a type is written with. */
const typeWords = (list) => list.flatMap((token, i) => {
  if (token.node) return typeWords(token.node.tokens ?? [])
  if (!named(token) || list[i + 1]?.text === '.') return []
  return [list[i - 1]?.text === '.' ? `${list[i - 2]?.text}.${token.text}` : token.text, ...(token.types ?? [])]
}).filter((name) => !['some', 'any', 'static'].includes(name))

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
  return last.some(({ text }) => VALUE_WORDS.has(text) || text === '=') ? [] : last
}

/** An expression without what says that it is there: `name!!`, `name?`. */
export const unmarked = (tokens) => tokens.slice(0, tokens.findLastIndex(({ text }, i) => !i || !['!', '!!', '?'].includes(text)) + 1)

/** The last step of a chain such as `a.b(c) { d }`: a `node` by itself, else its `name` and what it is read or called `on`. */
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
  return { name: step.text + macro, at: step.start, types: step.types, args, block, on: DOTS.has(tokens[end - 2]?.text) ? tokens.slice(0, end - 2) : undefined }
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
