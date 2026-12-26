// What a text in Kotlin, Swift or Rust can say: the strings an expression comes down to, through an `if`, a `val`, a list,
// a function's result, a property and, for a parameter, what each caller gives it. For `interface-text.mjs`.
import { KEEPS_ID, KEEPS_MESSAGE, raised, REWORDED, sentence, TRANSLATED } from './phrases.mjs'
import { Settled } from './settled.mjs'
import { argument, armsOf, CHOICE, enclosing, GIVES_BLOCK, HANDS_ON, kindName, lastSaid, lastStep, Names, unlabelled, unmarked } from './source-names.mjs'
import { HOLE, itemsOf, receiver } from './source-tree.mjs'

/** Calls that give the text they are called on back, or one like it. */
const KEEPS = new Set([
  'trim', 'uppercase', 'uppercased', 'lowercase', 'lowercased', 'capitalized', 'replaceFirstChar', 'replace', 'replacingOccurrences', 'take', 'takeIf',
  'orEmpty', 'ifBlank', 'ifEmpty', 'getOrDefault', 'joinToString', 'joined', 'filter', 'filterNotNull', 'firstOrNull', 'toString',
  'entries', 'chunked', 'jsonPrimitive', 'content', 'contentOrNull',
  'into', 'to_owned', 'to_string', 'into_owned', 'clone', 'cloned', 'as_ref', 'as_deref', 'as_str', 'unwrap', 'expect', 'unwrap_or', 'unwrap_or_else',
  'unwrap_or_default', 'or', 'or_else', 'iter', 'into_iter', 'collect', 'join', 'concat', 'chain', 'flatten', 'last', 'first', 'pop',
  'copied', 'rev', 'skip', 'next', 'nth', 'lines', 'find', 'trimStart', 'trimEnd', 'trim_start', 'trim_end', 'to_lowercase', 'to_uppercase', 'as_bytes', 'into_bytes',
])
/** Calls that give a part of the text they are called on, by the text they are given. */
const CUTS = new Set(['trim_matches', 'trim_start_matches', 'trim_end_matches', 'strip_prefix', 'strip_suffix', 'removePrefix', 'removeSuffix'])
/** Calls that hold what they are given. */
const HOLDS = new Set(['listOf', 'listOfNotNull', 'mutableListOf', 'setOf', 'mapOf', 'linkedMapOf', 'mutableStateOf', 'Some', 'Ok', 'Err', 'Borrowed', 'Owned', 'truncate'])
/** Kotlin calls that read a field of JSON by its key. */
const READS = new Set(['text', 'string'])
/** Calls whose text is what their block appends. */
const BUILDS = new Set(['buildAnnotatedString', 'buildString'])
/** What reads the message of a caught failure. */
const FAILED = { kotlin: new Set(['message', 'localizedMessage']), swift: new Set(['localizedDescription']) }
const MESSAGE = 'what a failure or the computer says'
const ID = "the computer's own word for a status or kind"
/** What a field says that no source gives a text: it is told only in a place of a phrase whose words are translated too. */
const SENT = { node: {}, words: HOLE, unwritten: 'what the computer sends' }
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
const BRACES = { '{{': '{', '}}': '}' }
const CONSTANT = /^[A-Z][A-Z\d_]+$/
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
    this.answers = new Settled()
    /** What no source writes, by the place that reads it. */
    this.unwritten = new Map()
  }

  /**
   * The strings an expression can come down to with nothing translating them, as `[{ node, words, sentence?, by? }]`: one
   * that fills in a `sentence` tells which strings write that. What no source writes, such as a caught failure's message,
   * is told in `unwritten`, with the place that reads it for `node`.
   */
  texts(scope, tokens, slot) {
    return this.whole(this.said(scope, tokens, slot)).filter((one) => one !== SENT)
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
    const closure = tokens[from]?.text === '|' || (tokens[from]?.text === '||' && tokens.length > from + 1)
    if (closure) from = tokens[from].text === '||' ? from + 1 : tokens.findIndex(({ text }, i) => i > from && text === '|') + 1
    const words = tokens.slice(from)
    if (!words.length) return []
    if (closure && words.length === 1 && words[0].node?.kind === '{') return this.gives(words[0].node, slot)
    const each = (parts) => this.chosen(parts).flatMap((part) => (part.length ? this.said(scope, part, slot) : []))
    if (words[0].text === 'if') return each(branches(words))
    if (words[0].text === CHOICE[this.language]) return this.arms(words.find(({ node }, i) => i && node?.kind === '{')?.node, slot)
    const ternary = this.language === 'swift' && sides(words)
    if (ternary) return each(ternary)
    if (words.some(({ text }) => COMPARES.has(text))) return []
    const instead = words.findIndex(({ text }, i) => i && (text === '?:' || text === '??'))
    // `?: return …` leaves; what it returns is no value of this.
    if (instead > 0) return each([words.slice(0, instead), LEAVES.has(words[instead + 1]?.text) ? [] : words.slice(instead + 1)])
    const infix = words.findIndex(({ text }, i) => i && i < words.length - 1 && (text === 'to' || text === 'as') && !['.', '?.'].includes(words[i - 1].text))
    if (infix > 0) {
      if (words[infix].text === 'as') return each([words.slice(0, infix)])
      return slot === undefined ? [] : slot ? this.put(scope, words.slice(0, infix), words.slice(infix + 1)) : this.said(scope, words.slice(0, infix))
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
    const { node } = parts[first][0]
    return [{ node, words: whole(written) }, ...said.flatMap((some, i) => some.map((one) => placed(one, node, (words) => whole(written.with(i, words)))))]
  }

  /** Each value of a `when`, `switch` or `match`. */
  arms(block, slot) {
    return block ? this.chosen(armsOf(block)).flatMap((value) => this.said({ level: block }, value, slot)) : []
  }

  /** A string, a name, a list or a call, with what it is called on. */
  chain(scope, tokens, slot) {
    const list = unmarked(tokens)
    const [vec, bang, items] = list
    if (vec?.text === 'vec' && bang?.text === '!' && items?.node?.kind === '[' && list.length === 3) return this.bracket(items.node, slot)
    if (slot === undefined && list.length > 1 && list.at(-1).node?.kind === '[') return this.under(scope, list.slice(0, -1), list.at(-1).node)
    const step = lastStep(tokens)
    const { node, name, at, args, block, on } = step
    if (node) return this.bracket(node, slot)
    if (!name) return []
    if (args || block) return this.called(scope, step, slot)
    const said = this.valued(scope, name, on, slot, at)
    if (!KEEPS_MESSAGE.test(name) || (!on && this.find(scope, name, at)?.values?.every(({ value }) => value && this.translates(value)))) return said
    // What a message says is told here, not again where it comes from.
    return [this.read(scope, at, MESSAGE), ...beside(said)]
  }

  /** Whether an expression calls the translator: `gaps.iter().map(|gap| tr(gap)).collect()`. */
  translates(tokens) {
    return tokens.some(({ text, node }, i) => (node ? this.translates(node.tokens) : this.translators.has(text) && tokens[i + 1]?.node?.kind === '('))
  }

  /** What a name says, or a member of what it is read off (`on`). */
  valued(scope, name, on, slot, at) {
    if (!on) return this.named(scope, name, slot, at)
    const path = this.pathOf(on)
    const constants = path ? this.meant(this.constants, [...path, name], scope.level.source) : []
    if (constants.length) return constants.flatMap((one) => this.held(one, slot))
    const part = Math.max(['first', 'second', 'third'].indexOf(name), this.partOf(scope, on, name))
    if (part >= 0 && slot === undefined) return this.said(scope, on, part)
    const owner = this.ownerOf(scope, on)
    const members = owner ? this.members(owner, name) : []
    if (members.length) {
      const said = this.property(owner, name, slot)
      return KEEPS_ID.test(name) && isText(members) && !told(this.whole(said)).length ? [this.read(scope, at, ID)] : said
    }
    if (name === 'rawValue') return this.raw(scope, owner, on)
    if (FAILED[this.language]?.has(name)) return [this.read(scope, at, MESSAGE)]
    if (KEEPS_ID.test(name)) return [this.read(scope, at, ID)]
    if (CAPITALIZES.has(name)) return this.capitals(scope, on, slot)
    return KEEPS.has(name) ? this.said(scope, on, slot) : []
  }

  /** What a map, a list or JSON holds under what is between a node's brackets: `LABELS[id]`, `data["reason"]`, `data.get("reason")`. */
  under(scope, on, node) {
    // One of a map is the second of its pairs.
    const said = [undefined, 1].flatMap((slot) => this.said(scope, on, slot))
    const [key, other] = node.tokens
    if (other || key?.text !== 'string' || told(this.whole(said)).length) return said
    return [KEEPS_MESSAGE.test(key.node.words) ? this.read(scope, node.start, MESSAGE) : SENT]
  }

  /**
   * What is put into a place, `"reason" to issue`. One whose words are translated too takes none as the computer sends them:
   * the translator has to get them, or the sentence they fill in.
   */
  put(scope, [key], value, slot) {
    const said = this.said(scope, value, slot)
    const name = key?.node?.words
    return TRANSLATED.has(name) && this.whole(said).some(({ unwritten }) => unwritten) ? [this.read(scope, value[0].start, `what fills {${name}}`), ...beside(said)] : said
  }

  /**
   * The texts written in the sources that are for a person wherever they go (`meant`), but for a log, those a `+` puts
   * together as the parts they are written in (`part`). `raises` are the macros whose error is one by its capital letter.
   */
  sentences({ meant = sentence, raises }) {
    const written = ({ tokens }, meant) => tokens.flatMap(({ node }, i) => {
      if (!node || logged(tokens, i)) return []
      const part = [tokens[i - 1], tokens[i + 1]].some((token) => token?.text === '+')
      const words = node.kind === 'string' && (templated(node) ? this.template(node).join('') : node.words)
      const error = tokens[i - 1]?.text === '!' && raises?.has(tokens[i - 2]?.text)
      return [...(words && meant(words) ? [{ node, words, part }] : []), ...written(node, error ? raised : meant)]
    })
    return this.sources.flatMap(({ root }) => written(root, meant))
  }

  /** What a string, a list, a pair or a block says. */
  bracket(node, slot) {
    const scope = { level: node }
    if (node.kind === 'string') return slot === undefined ? [{ node, words: node.words }, ...node.children.flatMap((hole, i) => this.filling(node, hole, i))] : []
    if (node.kind === '{') return this.said(scope, lastSaid(node), slot)
    const parts = itemsOf(node)
    if (node.kind === '(' && parts.length > 1) return slot === undefined ? [] : slot === 1 ? this.put(scope, parts[0], unlabelled(node.source, parts[1])) : this.said(scope, unlabelled(node.source, parts[slot] ?? []))
    return parts.flatMap((part) => {
      // A Swift `key: value`.
      const colon = slot === undefined ? -1 : part.findIndex(({ text }) => text === ':')
      if (colon < 0) return this.said(scope, part, slot)
      return slot ? this.put(scope, part.slice(0, colon), part.slice(colon + 1), slot) : this.said(scope, part.slice(0, colon), slot)
    })
  }

  /** What a string fills in at one of its holes. */
  filling(string, hole, at) {
    const around = string.words.split(HOLE)
    const [before, after] = [around.slice(0, at + 1).join(HOLE), around.slice(at + 1).join(HOLE)]
    return this.said({ level: hole }, hole.tokens).map((one) => placed(one, string, (words) => before + words + after))
  }

  /** What a call gives back. */
  called(scope, { name, args, block, on, path }, slot) {
    if (this.translators.has(name)) return []
    const items = args ? itemsOf(args) : []
    const item = (tokens, slot) => this.said({ level: args }, unlabelled(args.source, tokens), slot)
    if (this.client.fills.has(name) || this.client.fills.has(`${on?.at(-1)?.text}.${name}`)) return items.flatMap((tokens, i) => item(tokens, i ? 1 : slot))
    const call = { level: scope.level, made: scope.made, name, on, sure: path || KEEPS.has(name), node: args }
    // `tasks::next()` is ours, whatever the `next()` of a list does.
    if (on && KEEPS.has(name) && this.resolve(call).length) return this.answered(call, slot)
    const given = () => items.flatMap((tokens) => item(tokens, slot))
    const answer = () => (block ? this.said({ level: block }, lastSaid(block), slot) : [])
    if (BUILDS.has(name)) return block ? this.appended(block) : []
    if (on && args && (name === 'get' || (READS.has(name) && this.language === 'kotlin'))) return this.under(scope, on, args)
    if (name === 'Pair' || name === 'Triple') return slot === undefined ? [] : item(items[slot] ?? [])
    if (name === 'withIndex' || name === 'enumerate') return slot === 1 ? this.said(scope, on) : []
    if (name === 'zip' && on) return slot === undefined ? [] : slot ? given() : this.said(scope, on)
    if (CAPITALIZES.has(name) && on && /upper|title/i.test(written(args ?? block))) return this.capitals(scope, on, slot)
    if (HANDS_ON.has(name) && (block || !KEEPS.has(name))) {
      if (block) return answer()
      // `.and_then(Value::as_str)`, `.map(str::to_owned)`: the same text as another type.
      const { name: by, on: type, args: called } = lastStep(items[0] ?? [])
      return on && type && !called && KEEPS.has(by) ? this.said(scope, on, slot) : given()
    }
    if (GIVES_BLOCK.has(name)) return answer()
    if (CUTS.has(name) && on) return this.said(scope, on, slot)
    if (KEEPS.has(name) && on) return [...this.said(scope, on, slot), ...(name === 'expect' ? [] : given()), ...(name.startsWith('if') ? answer() : [])]
    if (HOLDS.has(name) || (name === 'from' && this.language === 'rust')) return given()
    if (name === 'format!') return this.formatted(args, items, slot)
    return this.answered(call, slot)
  }

  /** What the functions of ours that a call reaches return. */
  answered(call, slot) {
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
    const texts = this.template(string)
    let next = 0
    const fills = parts.map((part, i) => {
      if (texts[i] !== HOLE) return []
      const [name] = part.slice(1, -1).split(':')
      const value = !name ? listed[next++] : /^\d+$/.test(name) ? listed[Number(name)]
        : (values.find((tokens) => named(tokens) && tokens[0].text === name)?.slice(2) ?? [{ text: name, start: string.start, end: string.end }])
      return value ? this.said({ level: args }, value, slot) : []
    })
    return [{ node: string, words: texts.join('') }, ...fills.flatMap((said, i) => said.map((one) => placed(one, string, (words) => texts.with(i, words).join(''))))]
  }

  /** A Rust template in parts, its `{…}` as holes: but a constant's text is part of the sentence. */
  template(string) {
    return string.words.split(PLACE).map((part, i) => {
      if (i % 2 === 0) return part
      const name = part.slice(1, -1)
      const said = CONSTANT.test(name) ? this.said({ level: string.parent }, [{ text: name, start: string.start, end: string.end }]) : []
      return BRACES[part] ?? (said.length === 1 && said[0].words ? said[0].words : HOLE)
    })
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

  /** What `work` finds for a `key` at a `slot`, each text once. */
  once(key, slot, work) {
    if (!this.known.has(key)) this.known.set(key, new Map())
    const known = this.known.get(key)
    if (!known.has(slot)) known.set(slot, {})
    return this.answers.of(known.get(slot), () => [...new Map(work().map((one) => [one.node ?? one.param, one])).values()])
  }

  /** What a function, or a computed value, returns. */
  returned(made, slot) {
    return this.once(made, slot, () => {
      // A Rust closure with a block of its own ends like a function.
      const [only, other] = made.value ?? []
      if (this.language === 'rust' && only?.node?.kind === '{' && !other) return this.gives(only.node, slot)
      if (made.value) return this.said({ level: made.level, made }, made.value, slot)
      return made.block && (made.kind !== 'function' || made.types.length) ? this.gives(made.block, slot) : []
    })
  }

  /** What a function's block gives back: what it ends with, and each `return` in it. */
  gives(block, slot) {
    const found = this.language === 'kotlin' ? [] : [{ level: block, tokens: lastSaid(block) }]
    const look = (level) => {
      for (const tokens of level.source.split(level.tokens)) {
        tokens.forEach(({ text }, i) => text === 'return' && tokens[i + 1] && found.push({ level, tokens: tokens.slice(i + 1) }))
        // The blocks of an `if` or a choice, also of one that is a value: `let line = match … { … }`.
        const branches = tokens.findIndex(({ text }) => BRANCHES.has(text) || text === '->' || text === '=>')
        tokens.forEach(({ node }, i) => branches >= 0 && i > branches && node?.kind === '{' && !node.role && look(node))
      }
    }
    look(block)
    const chosen = new Set(this.chosen(found.map(({ tokens }) => tokens)))
    return found.flatMap(({ level, tokens }) => (chosen.has(tokens) ? this.said({ level }, tokens, slot) : []))
  }

  /** What a value holds: what it starts as, and each one it is set to. */
  held(made, slot) {
    if (made.block) return this.returned(made, slot)
    if (made.held) return this.once(made, slot, () => this.carried(made, slot))
    return this.once(made, slot, () => {
      const wanted = made.slot ?? slot
      const set = (this.assignments.get(made.name) ?? []).filter((one) => !one.on && within(one, made.level))
      return [...(made.value ? this.said({ level: made.level }, made.value, wanted) : []), ...set.flatMap((one) => this.said({ level: one.level }, one.value, wanted))]
    })
  }

  /** What the values of a Swift `enum` hold at a place: `.failed("…")`, `Phase.failed("…")`. */
  carried({ source, held: { by, of, place, field } }, slot) {
    if (field) return this.literal(field, slot, this.typeNamed([of], source))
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
    const said = this.once(param, slot, () => {
      const passed = this.whole(this.callers(of).flatMap((call) => this.passed(call, of, { param, slot })))
      return of.kind === 'type' || of.makes ? orSent(passed, [param]) : passed
    })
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
      return orSent([
        ...members.flatMap((one) => (one.param ? [{ ...one, slot }] : this.held(one, slot))),
        ...set.flatMap((one) => this.said({ level: one.level }, one.value, slot)),
        ...(made ? this.memberwise(type, name, slot) : []),
        ...(this.language === 'kotlin' ? this.copied(type, name, slot) : []),
        ...this.literal(`${type.name}.${name}`, slot, type),
      ], members.filter(({ block }) => !block))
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
    const its = (this.literals.get(field) ?? []).filter(({ of, level }) => !type || this.typeNamed([of], level.source) === type)
    return its.flatMap(({ level, value }) => this.said({ level }, value, slot))
  }

  /** What a Swift struct without an `init` of its own is made with: `Swatch(label: "Black")`, or `.init(…)` with nothing but its fields. */
  memberwise(type, name, slot) {
    const its = ({ node, on }) => on?.length === 0 && itemsOf(node).every(([label, colon]) => colon?.text === ':' && this.members(type, label.text).length)
    return [...(this.calls.get(type.name) ?? []), ...(this.calls.get('init') ?? []).filter(its)].flatMap(({ node }) => {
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

/** The same for what a place on the way tells, where its callers' words may still count. */
const beside = (said) => told(said).map((one) => (one.param ? { ...one, told: true } : one))

/** Whether a field is written to hold a text. */
const isText = (fields) => fields.some(({ param, types = param?.types ?? [] }) => /^(?:String|str)$/.test(types[0]))

/** What a field says, or that the computer sends it when no source gives it a text. */
const orSent = (said, fields) => (said.some(({ words, param }) => words || param) || !isText(fields) ? said : [...said, SENT])

/** What is said at a place of a sentence written `by` a string, with the `sentence` it makes there. */
const placed = (one, by, fill) => (one.param || one === SENT ? one : { ...one, sentence: fill(one.sentence ?? one.words), by: [...(one.by ?? []), by] })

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

