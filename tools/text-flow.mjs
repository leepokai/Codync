// What a text in Kotlin, Swift or Rust can say: the strings an expression comes down to, through an `if`, a `val`, a list,
// a function's result, a property and, for a parameter, what each caller gives it. For `interface-text.mjs`.
import { KEEPS_FAILURE, REWORDED, sentence } from './phrases.mjs'
import { argument, enclosing, GIVES_BLOCK, HANDS_ON, kindName, lastSaid, lastStep, Names, unlabelled, unmarked } from './source-names.mjs'
import { HOLE, itemsOf, receiver } from './source-tree.mjs'

const CHOICES = new Set(['when', 'switch', 'match'])
/** Calls that give the text they are called on back, or one like it. */
const KEEPS = new Set([
  'trim', 'uppercase', 'uppercased', 'lowercase', 'lowercased', 'capitalized', 'replaceFirstChar', 'replace', 'replacingOccurrences', 'take', 'takeIf',
  'orEmpty', 'ifBlank', 'ifEmpty', 'getOrDefault', 'joinToString', 'joined', 'filter', 'filterNotNull', 'firstOrNull', 'toString',
  'entries', 'chunked',
  'into', 'to_owned', 'to_string', 'into_owned', 'clone', 'cloned', 'as_ref', 'as_deref', 'as_str', 'unwrap', 'expect', 'unwrap_or', 'unwrap_or_else',
  'unwrap_or_default', 'or', 'or_else', 'iter', 'into_iter', 'collect', 'join', 'concat', 'chain', 'flatten', 'last', 'first', 'get', 'pop',
])
/** Calls that hold what they are given. */
const HOLDS = new Set(['listOf', 'listOfNotNull', 'mutableListOf', 'setOf', 'mapOf', 'linkedMapOf', 'mutableStateOf', 'Some', 'Ok', 'Err', 'Borrowed', 'Owned', 'vec!', 'truncate'])
/** Calls whose text is what their block appends. */
const BUILDS = new Set(['buildAnnotatedString', 'buildString'])
/** What reads the message of a caught failure. */
const FAILED = { kotlin: new Set(['message', 'localizedMessage']), swift: new Set(['localizedDescription']) }
const FAILURE = 'what a failure says'
/** Calls that make a word to read of an id: `status.replaceFirstChar(Char::uppercase)`. */
const CAPITALIZES = new Set(['replaceFirstChar', 'capitalized', 'localizedCapitalized'])
/** Words before an expression that change nothing about it, and what makes one a yes or a no. */
const IDLE = new Set(['return', 'await', 'try', 'move', 'mut', '&', '*'])
const LEAVES = new Set(['return', 'throw', 'continue', 'break'])
/** Rust's macros whose texts are for whoever works on the code, or to compare one with. */
const MACROS = new Set([
  'trace', 'debug', 'info', 'warn', 'error', 'panic', 'unreachable', 'todo', 'assert', 'assert_eq', 'assert_ne', 'debug_assert', 'debug_assert_eq',
  'matches', 'include_str', 'env', 'concat',
])
/** What a Rust text is compared by, and the calls that look for one in another. */
const EQUAL = new Set(['==', '!='])
const SEEKS = new Set(['contains', 'starts_with', 'ends_with', 'strip_prefix', 'strip_suffix', 'split_once', 'trim_start_matches', 'trim_end_matches'])
/** What a Rust template fills in, or a brace it writes. */
const PLACE = /(\{\{|\}\}|\{[^{}]*\})/
const COMPARES = new Set(['==', '!=', '===', '!==', '<', '>', '<=', '>=', '&&', '||', 'is', 'in', '='])
const BRANCHES = new Set(['if', 'else', 'when', 'switch', 'match', 'for', 'while', 'loop', 'do', 'try', 'catch', 'guard'])

/**
 * What the texts of an app can say. `client` tells how it is written: its `language`, and by name the calls that translate
 * their text (`translators`, `speaks`) and those that fill values into a template (`fills`).
 */
export class TextFlow extends Names {
  constructor(files, client) {
    super(files, client.language)
    this.client = client
    this.translators = new Set([...client.translators, ...client.speaks])
    this.known = new Map()
    /** What no source writes, by the place that reads it. */
    this.unwritten = new Map()
  }

  /**
   * The strings an expression can come down to with nothing translating them, as `[{ node, words, sentence? }]`. What no
   * source writes, such as a caught failure's message, is told in `unwritten`, with the place that reads it for `node`.
   */
  texts(scope, tokens) {
    return this.whole(this.said(scope, tokens))
  }

  /** What was said, with each parameter in it as what its callers give. */
  whole(said) {
    return said.flatMap((one) => (one.param ? this.given(one) : [one]))
  }

  /**
   * What an expression says: strings, and the parameters of the function it stands in, `{ of, param, slot }`. `scope` is
   * where it stands, `{ level, made? }`; `slot` asks for one part of a pair, or of each pair in a list.
   */
  said(scope, tokens, slot) {
    // Kotlin's `try { this } catch (…) { or this }`.
    if (tokens[0]?.text === 'try' && tokens[1]?.node?.kind === '{') return tokens.flatMap(({ node }) => (node?.kind === '{' ? this.bracket(node, slot) : []))
    let from = 0
    while (IDLE.has(tokens[from]?.text) && from < tokens.length - 1) from++
    // What a Rust closure gives back: `|bot| bot.name`, `|| "own folder".into()`.
    if (tokens[from]?.text === '||' && tokens.length > from + 1) from++
    else if (tokens[from]?.text === '|') from = tokens.findIndex(({ text }, i) => i > from && text === '|') + 1
    const words = tokens.slice(from)
    if (!words.length) return []
    const each = (parts) => this.chosen(parts).flatMap((part) => (part.length ? this.said(scope, part, slot) : []))
    if (words[0].text === 'if') return each(branches(words))
    if (CHOICES.has(words[0].text)) return this.arms(words.find(({ node }, i) => i && node?.kind === '{')?.node, slot)
    const ternary = this.language === 'swift' && sides(words)
    if (ternary) return each(ternary)
    if (words.some(({ text }) => COMPARES.has(text))) return []
    const instead = words.findIndex(({ text }, i) => i && (text === '?:' || text === '??'))
    // `?: return …` leaves; what it returns is no value of this.
    if (instead > 0) return each([words.slice(0, instead), LEAVES.has(words[instead + 1]?.text) ? [] : words.slice(instead + 1)])
    const infix = words.findIndex(({ text }, i) => i && i < words.length - 1 && (text === 'to' || text === 'as') && !['.', '?.'].includes(words[i - 1].text))
    if (infix > 0) {
      if (words[infix].text === 'as') return each([words.slice(0, infix)])
      return slot === undefined ? [] : this.said(scope, slot ? words.slice(infix + 1) : words.slice(0, infix))
    }
    if (words.some(({ text }, i) => i && text === '+')) return this.joined(scope, words, slot)
    return this.chain(scope, words, slot)
  }

  /**
   * The sides of a choice that say something: where one gives the translator what another shows as it is
   * (`if (group.named) group.title else tr(group.title)`), the code tells its own words from someone's.
   */
  chosen(sides) {
    const said = sides.map((tokens) => tokens.map(({ node, text }) => (node ? node.source.text.slice(node.start, node.end) : text)).join(''))
    const translated = sides.map((tokens) => {
      const { name, args } = tokens.length ? lastStep(tokens) : {}
      return args && this.translators.has(name) ? args.source.text.slice(args.from, args.to).replace(/\s/g, '') : undefined
    })
    return sides.filter((_, i) => !translated.includes(said[i]))
  }

  /** `"a" + b + "c"` is one text, with a hole for `b`; what `b` says is another. */
  joined(scope, words, slot) {
    const parts = [[]]
    words.forEach((token) => (token.text === '+' ? parts.push([]) : parts.at(-1).push(token)))
    const written = parts.map((part) => (part.length === 1 && part[0].text === 'string' ? part[0].node.words : undefined))
    const said = parts.map((part, i) => this.said(scope, part, slot).filter(({ node }) => written[i] === undefined || node !== part[0].node))
    const first = written.findIndex((text) => text !== undefined)
    if (first < 0 || slot !== undefined) return said.flat()
    const whole = (texts) => texts.map((text) => text ?? HOLE).join('')
    return [{ node: parts[first][0].node, words: whole(written) }, ...said.flatMap((some, i) => some.map((one) => placed(one, (words) => whole(written.with(i, words)))))]
  }

  /** Each value of a `when`, `switch` or `match`. */
  arms(block, slot) {
    if (!block) return []
    const { source, tokens } = block
    const swift = this.language === 'swift'
    const starts = tokens.flatMap(({ text, fresh }, i) => ((swift ? (text === 'case' || text === 'default') && (!i || fresh) : text === '->' || text === '=>') ? [i] : []))
    const values = starts.map((start, i) => {
      const from = swift ? tokens.findIndex(({ text }, at) => at > start && text === ':') + 1 : start + 1
      return (swift ? source.split(tokens.slice(from, starts[i + 1])).at(-1) : tokens[from]?.node?.kind === '{' ? [tokens[from]] : source.split(tokens.slice(from))[0]) ?? []
    })
    return this.chosen(values).flatMap((value) => this.said({ level: block }, value, slot))
  }

  /** A string, a name, a list or a call, with what it is called on. */
  chain(scope, tokens, slot) {
    const list = unmarked(tokens)
    // One of a map is the second of its pairs.
    if (slot === undefined && list.length > 1 && list.at(-1).node?.kind === '[') return [undefined, 1].flatMap((part) => this.chain(scope, list.slice(0, -1), part))
    const { node, name, at, args, block, on } = lastStep(tokens)
    if (node) return this.bracket(node, slot)
    if (!name) return []
    if (args || block) return this.called(scope, { name, args, block, on }, slot)
    const said = this.valued(scope, name, on, slot, at)
    if (!KEEPS_FAILURE.test(name)) return said
    // What a failure says is told here, not again where it comes from.
    return [this.read(scope, at, FAILURE), ...told(said).map((one) => (one.param ? { ...one, told: true } : one))]
  }

  /** What a name says, or a member of what it is read off (`on`). */
  valued(scope, name, on, slot, at) {
    if (!on) return this.named(scope, name, slot, at)
    const part = ['first', 'second', 'third'].indexOf(name)
    if (part >= 0 && slot === undefined) return this.said(scope, on, part)
    const owner = this.ownerOf(scope, on)
    if (owner && this.members(owner, name).length) return this.property(owner, name, slot)
    if (name === 'rawValue') return this.raw(scope, owner, on)
    if (FAILED[this.language]?.has(name)) return [this.read(scope, at, FAILURE)]
    if (CAPITALIZES.has(name)) return this.capitals(scope, on, slot)
    return KEEPS.has(name) ? this.said(scope, on, slot) : []
  }

  /**
   * The texts written in the sources that are for a person wherever they go (`meant`), but for a log, those a `+` puts
   * together as the parts they are written in (`part`).
   */
  sentences(meant = sentence) {
    const written = ({ tokens }) => tokens.flatMap(({ node }, i) => {
      if (!node || logged(tokens, i)) return []
      const part = [tokens[i - 1], tokens[i + 1]].some((token) => token?.text === '+')
      const words = node.kind === 'string' && (templated(node) ? filled(node.words) : node.words)
      return [...(words && meant(words) ? [{ node, words, part }] : []), ...written(node)]
    })
    return this.sources.flatMap(({ root }) => written(root))
  }

  /** What a string, a list, a pair or a block says. */
  bracket(node, slot) {
    const scope = { level: node }
    if (node.kind === 'string') return slot === undefined ? [{ node, words: node.words }, ...node.children.flatMap((hole, i) => this.filling(node, hole, i))] : []
    if (node.kind === '{') return this.said(scope, lastSaid(node), slot)
    const parts = itemsOf(node)
    if (node.kind === '(' && parts.length > 1) return slot === undefined ? [] : this.said(scope, parts[slot] ?? [])
    return parts.flatMap((part) => this.said(scope, entry(part, slot), slot))
  }

  /** What a string fills in at one of its holes. */
  filling(string, hole, at) {
    const around = string.words.split(HOLE)
    const [before, after] = [around.slice(0, at + 1).join(HOLE), around.slice(at + 1).join(HOLE)]
    return this.said({ level: hole }, hole.tokens).map((one) => placed(one, (words) => before + words + after))
  }

  /** What a call gives back. */
  called(scope, { name, args, block, on }, slot) {
    if (this.translators.has(name)) return []
    const items = args ? itemsOf(args) : []
    const item = (tokens, slot) => this.said({ level: args }, unlabelled(args.source, tokens), slot)
    const given = () => items.flatMap((tokens) => item(tokens, slot))
    const answer = () => (block ? this.said({ level: block }, lastSaid(block), slot) : [])
    if (BUILDS.has(name)) return block ? this.appended(block) : []
    if (name === 'Pair' || name === 'Triple') return slot === undefined ? [] : item(items[slot] ?? [])
    if (name === 'withIndex' || name === 'enumerate') return slot === 1 ? this.said(scope, on) : []
    if (name === 'zip' && on) return slot === undefined ? [] : slot ? given() : this.said(scope, on)
    if (CAPITALIZES.has(name) && on && /upper|title/i.test(written(args ?? block))) return this.capitals(scope, on, slot)
    if (HANDS_ON.has(name) && (block || !KEEPS.has(name))) return block ? answer() : given()
    if (GIVES_BLOCK.has(name)) return answer()
    if (KEEPS.has(name) && on) return [...this.said(scope, on, slot), ...(name === 'expect' ? [] : given()), ...(name.startsWith('if') ? answer() : [])]
    if (HOLDS.has(name) || (name === 'from' && this.language === 'rust')) return given()
    if (name === 'format!') return this.formatted(args, items, slot)
    const call = { level: scope.level, made: scope.made, name, on, node: args }
    if (this.client.fills.has(name) || this.client.fills.has(`${on?.at(-1)?.text}.${name}`)) return items.flatMap((tokens, i) => item(tokens, i ? 1 : slot))
    return this.resolve(call).flatMap((made) => {
      if (made.param) return [{ ...made, slot }]
      if (made.kind !== 'function' || made.makes) return []
      const said = this.rewords(made) ? [{ of: made, param: made.params[0], slot }, ...this.returned(made, slot)] : this.returned(made, slot)
      // What it returns of its own parameters is what this call gives it.
      return said.flatMap((one) => (one.of !== made ? [one] : one.told ? told(this.passed(call, made, one)) : this.passed(call, made, one)))
    })
  }

  /** What a Rust `format!` says: its template, and what each `{…}` in it is filled with. */
  formatted(args, [template, ...values], slot) {
    const string = template?.[0].node
    if (string?.kind !== 'string') return []
    const named = (tokens) => tokens[1]?.text === '='
    const listed = values.filter((tokens) => !named(tokens))
    const parts = string.words.split(PLACE)
    const texts = parts.map((part, i) => (i % 2 ? filled(part) : part))
    let next = 0
    const fills = parts.flatMap((part, i) => {
      if (texts[i] !== HOLE) return []
      const [name] = part.slice(1, -1).split(':')
      const value = !name ? listed[next++] : /^\d+$/.test(name) ? listed[Number(name)]
        : (values.find((tokens) => named(tokens) && tokens[0].text === name)?.slice(2) ?? [{ text: name, start: string.start, end: string.end }])
      return value ? this.said({ level: args }, value, slot).map((one) => placed(one, (words) => texts.with(i, words).join(''))) : []
    })
    return [{ node: string, words: texts.join('') }, ...fills]
  }

  /** The words made of the ids `on` can be, or that some are where the sources don't say which. */
  capitals(scope, on, slot) {
    const ids = this.said(scope, on, slot).filter(({ param, unwritten }) => !param && !unwritten)
    if (ids.length) return ids.map(({ node, words }) => ({ node, words: words.charAt(0).toUpperCase() + words.slice(1) }))
    return [this.read(scope, on[0].start, 'an id with a capital')]
  }

  /** What no source writes, where the code reads it: the same for each who asks. */
  read({ level: { source } }, start, unwritten) {
    const place = `${source.file}:${start}`
    if (!this.unwritten.has(place)) this.unwritten.set(place, { node: { source, start }, words: HOLE, unwritten })
    return this.unwritten.get(place)
  }

  /** What a Swift `enum` writes its cases as (`case inline = "Inline"`, else its name), or that a raw value is, where the sources don't say which. */
  raw(scope, owner, on) {
    if (!owner?.enumerated) return [this.read(scope, on[0].start, 'a raw value')]
    const { source, tokens } = owner.block
    const cases = source.split(tokens).filter(([first]) => first.text === 'case').flatMap((line) => source.split(line.slice(1), true))
    return cases.map((one) => {
      const { node } = one.at(-1)
      return node?.kind === 'string' ? { node, words: node.words } : { node: { source, start: one[0].start }, words: one[0].text }
    })
  }

  /** Whether a function gives a text it takes back in another form (`messagePreview(text)`), with no translator on the way. */
  rewords(made) {
    const [taken, other] = made.params
    if (other || !REWORDED.has(taken?.name) || [taken, made].some(({ types }) => types.join() !== 'String')) return false
    const [from, to] = made.block ? [made.block.from, made.block.to] : [made.value?.[0].start, made.value?.at(-1).end]
    return ![...this.translators].some((name) => (this.calls.get(name) ?? []).some(({ source, node }) => source === made.source && node.start >= from && node.end <= to))
  }

  /** What one call gives a function for a parameter. */
  passed(call, made, { param, slot }) {
    const tokens = call.node && argument(call, made.params, param)
    if (tokens) return this.said({ level: call.node }, tokens, slot)
    return param.value ? this.said({ level: made.level }, param.value, slot) : []
  }

  /** What a builder's block appends. */
  appended(level) {
    const here = level.tokens.flatMap(({ node }, i) =>
      node?.kind === '(' && /^append(?:Line)?$/.test(level.tokens[i - 1]?.text) ? this.said({ level: node }, itemsOf(node)[0] ?? []) : [])
    return [...here, ...level.children.flatMap((child) => this.appended(child))]
  }

  /** Runs `work` once for each `key`; asked again while it runs, a name that leads back to itself says nothing. */
  once(key, slot, work) {
    if (!this.known.has(key)) this.known.set(key, new Map())
    const known = this.known.get(key)
    if (!known.has(slot)) {
      known.set(slot, [])
      known.set(slot, [...new Map(work().map((one) => [one.node ?? one.param, one])).values()])
    }
    return known.get(slot)
  }

  /** What a function, or a computed value, returns. */
  returned(made, slot) {
    return this.once(made, slot, () => {
      if (made.value) return this.said({ level: made.level, made }, made.value, slot)
      if (!made.block || (made.kind === 'function' && !made.types.length)) return []
      const found = this.language === 'kotlin' ? [] : [{ level: made.block, tokens: lastSaid(made.block) }]
      const look = (level) => {
        for (const tokens of level.source.split(level.tokens)) {
          tokens.forEach(({ text }, i) => text === 'return' && tokens[i + 1] && found.push({ level, tokens: tokens.slice(i + 1) }))
          tokens.forEach(({ node }, i) => node?.kind === '{' && !node.role && (BRANCHES.has(tokens[0].text) || BRANCHES.has(tokens[i - 1]?.text) || tokens[i - 1]?.text === '->') && look(node))
        }
      }
      look(made.block)
      const chosen = new Set(this.chosen(found.map(({ tokens }) => tokens)))
      return found.flatMap(({ level, tokens }) => (chosen.has(tokens) ? this.said({ level }, tokens, slot) : []))
    })
  }

  /** What a value holds: what it starts as, and each one it is set to. */
  held(made, slot) {
    if (made.block) return this.returned(made, slot)
    if (made.held) return this.once(made, slot, () => this.carried(made.held, slot))
    return this.once(made, slot, () => {
      const wanted = made.slot ?? slot
      const set = (this.assignments.get(made.name) ?? []).filter((one) => !one.on && within(one, made.level))
      return [...(made.value ? this.said({ level: made.level }, made.value, wanted) : []), ...set.flatMap((one) => this.said({ level: one.level }, one.value, wanted))]
    })
  }

  /** What the values of a Swift `enum` hold at a place: `.failed("…")`, `Phase.failed("…")`. */
  carried({ by, of, place, field }, slot) {
    if (field) return this.literal(field, slot)
    if (this.language === 'rust') {
      return (this.calls.get(by) ?? []).filter(({ level, on }) => kindName(level, on) === of)
        .flatMap(({ node }) => this.said({ level: node }, itemsOf(node)[place] ?? [], slot))
    }
    const has = ({ enumerated, block }) => enumerated && block.source.split(block.tokens).some((tokens) => tokens[0].text === 'case' && tokens.some(({ text }) => text === by))
    return (this.calls.get(by) ?? []).filter(({ on }) => on && (!on.length || this.types.get(on.at(-1).text)?.some(has))).flatMap(({ node }) => {
      const tokens = itemsOf(node)[place]
      return tokens ? this.said({ level: node }, unlabelled(node.source, tokens), slot) : []
    })
  }

  /** The strings the callers of a function, or of a type's constructor, give it for one parameter. */
  given({ of, param, slot, told: known }) {
    const said = this.once(param, slot, () => this.whole(this.callers(of).flatMap((call) => this.passed(call, of, { param, slot }))))
    return known ? told(said) : said
  }

  /** What a name says where it stands. */
  named(scope, name, slot, at) {
    const found = this.find(scope, name, at)
    if (!found) return this.language === 'rust' ? this.called(scope, { name }, slot) : []
    if (found.param) return [{ ...found, slot }]
    if (found.values) return found.values.flatMap((one) => this.held(one, slot))
    return found.type ? this.property(found.type, name, slot) : this.said(found.scope, found.tokens, found.slot ?? slot)
  }

  /** What a property of a type says, with what its methods and, for a Swift struct, its callers set it to. */
  property(type, name, slot) {
    return this.once(`${type.source.file}:${type.name}.${name}`, slot, () => {
      const members = this.members(type, name)
      const set = (this.assignments.get(name) ?? []).filter((one) => {
        if (one.on && !['self', 'this'].includes(one.on[0]?.text)) return this.language === 'rust' && this.ownerOf({ level: one.level }, one.on)?.name === type.name
        return enclosing(one.level, 'type')?.name === type.name && !members.some(({ level }) => level && !one.on && within(one, level))
      })
      const made = this.language === 'swift' && !(this.functions.get(type.name) ?? []).some((one) => one.makes) && members.some((one) => !one.param && !one.block)
      return [
        ...members.flatMap((one) => (one.param ? [{ ...one, slot }] : this.held(one, slot))),
        ...set.flatMap((one) => this.said({ level: one.level }, one.value, slot)),
        ...(made ? this.memberwise(type, name, slot) : []),
        ...(this.language === 'kotlin' ? this.copied(type, name, slot) : []),
        ...this.literal(`${type.name}.${name}`, slot, type),
      ]
    })
  }

  /** What copies of a Kotlin data class are given: `state.copy(error = "…")`. */
  copied(type, name, slot) {
    return (this.calls.get('copy') ?? []).flatMap(({ node, level, on }) => {
      const parts = itemsOf(node)
      const part = parts.find(([label, equals]) => label.text === name && equals?.text === '=')
      if (!part || !on) return []
      const owner = this.typeOf({ level }, on)
      const its = owner ? owner.name === type.name : parts.every(([label]) => type.params?.some((one) => one.name === label.text))
      return its ? this.said({ level: node }, part.slice(2), slot) : []
    })
  }

  /** What a Rust struct's literals give a field, `Fields.title`: those of `type`, when more than one has its name. */
  literal(field, slot, type) {
    const its = (this.literals.get(field) ?? []).filter(({ level }) => !type || this.typeNamed([type.name], level.source) === type)
    return its.flatMap(({ level, value }) => this.said({ level }, value, slot))
  }

  /** What a Swift struct without an `init` of its own is made with. */
  memberwise(type, name, slot) {
    return (this.calls.get(type.name) ?? []).flatMap(({ node }) => {
      const part = itemsOf(node).find(([label, colon]) => label.text === name && colon?.text === ':')
      return part ? this.said({ level: node }, part.slice(2), slot) : []
    })
  }
}

/**
 * Whether what `tokens[i]` holds is given to a log: `Log.w(TAG, "…")`, `Logger(…).error("…")`, or in Rust `tracing::warn!(…)`,
 * `panic!(…)`, `.expect("…")` and an attribute's `reason`; or only looked for in another text, `line.contains("…")`.
 */
function logged(tokens, i) {
  const [before, name] = [tokens[i - 1]?.text, tokens[i - 2]?.text]
  const after = tokens[i + 1]?.text
  if (tokens[i].text === 'string' && (EQUAL.has(before) || EQUAL.has(after) || after === '=>' || (after === '|' && before !== '=>'))) return true
  if (name === '.' && SEEKS.has(before)) return true
  if (before === '!') return MACROS.has(name)
  if (before === '#' || (before === 'expect' && name === '.')) return true
  return name === '.' && receiver(tokens, i - 2).some(({ text }) => /^(?:log(?:ger)?|\w+Log)$/i.test(text))
}

/** Whether a Rust string is a macro's template, with values in its `{…}`. */
const templated = ({ source, parent, start }) => source.language === 'rust' && /\b(?!json)\w+!$/.test(source.bare.slice(Math.max(0, parent.start - 20), parent.start)) && start >= parent.from

/** What was said without what no source writes: a place on the way tells that. */
const told = (said) => said.filter(({ unwritten }) => !unwritten)

/** What is said at a place of a sentence, with the `sentence` it makes there. */
const placed = (one, fill) => (one.param ? one : { ...one, sentence: fill(one.sentence ?? one.words) })

/** What is written between a level's brackets. */
const written = ({ source, from, to }) => source.text.slice(from, to)

/** Whether an assignment stands in a level. */
const within = (one, level) => one.level.source === level.source && one.at >= level.from && one.at < level.to

/** The sides of an `if` that is an expression. */
function branches(words) {
  const other = words.findIndex(({ text }) => text === 'else')
  const first = words.slice(0, other < 0 ? undefined : other)
  const block = first.findLast(({ node }) => node?.kind === '{')
  return [block ? [block] : first.slice(2), other < 0 ? [] : words.slice(other + 1)]
}

/** The sides of `condition ? this : or this`, or undefined for anything else. */
function sides(words) {
  const asks = (i) => words[i].text === '?' && words[i].start > words[i - 1].end
  const from = words.findIndex((_, i) => i && asks(i))
  if (from < 0) return undefined
  let nested = 0
  const to = words.findIndex(({ text }, i) => {
    if (i <= from) return false
    if (asks(i)) nested++
    return text === ':' && nested-- === 0
  })
  return [words.slice(from + 1, to), words.slice(to + 1)]
}

/** The template of a Rust `format!` with its `{…}` as holes. */
const filled = (words) => words.split(PLACE).map((part, i) => (i % 2 ? ({ '{{': '{', '}}': '}' })[part] ?? HOLE : part)).join('')

/** What an item of a list says at `slot`: the value of a Swift `key: value` for 1. */
function entry(tokens, slot) {
  const colon = slot === undefined ? -1 : tokens.findIndex(({ text }) => text === ':')
  return colon < 0 ? tokens : slot ? tokens.slice(colon + 1) : tokens.slice(0, colon)
}
