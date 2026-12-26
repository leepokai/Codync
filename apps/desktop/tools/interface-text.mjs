// The desktop's half of the rule on interface text (tools/interface-text.mjs has the phones'): what a view shows goes
// through the translator, and what the translator is given is a phrase of the catalogs. TypeScript says what a name
// stands for, so a text is followed through a constant, a function or a component's prop into another file, and told in
// the file that writes it.
import { readFileSync } from 'node:fs'
import { basename } from 'node:path'
import ts from 'typescript'
import { CATALOG, KEEPS_ID, KEEPS_MESSAGE, Phrases, quoted, REWORDED, sentence, TRANSLATED, worded } from '../../../tools/phrases.mjs'
import { HOLE } from '../../../tools/source-tree.mjs'

const phrases = new Phrases(readFileSync(new URL(`../../../${CATALOG}`, import.meta.url), 'utf8'))
const GUIDE = '(docs/guides/localization.md#what-is-checked)'

/** Calls that look their text up in the catalogs. */
const TRANSLATORS = new Set(['tr', 'trNow', 'translate', 'sshMessage'])
/** Calls that build a sentence of their own in the app's language. */
const SPEAKS = new Set(['resetLine'])
/** Attributes of an element that a person sees or hears. */
const SHOWN = /^(?:title|alt|label|placeholder|aria-(?:label|description|valuetext|roledescription|placeholder))$/
/** What Electron shows of the options it is given: a menu's items, a dialog, a notification, a window's title. */
const OPTIONS = /^(?:MenuItemConstructorOptions|(?:Open|Save)DialogOptions|FileFilter|MessageBoxOptions|NotificationConstructorOptions|BrowserWindowConstructorOptions)$/
const OPTION = /^(?:label|sublabel|name|title|subtitle|body|message|detail|buttons|buttonLabel|checkboxLabel)$/
/** Calls that give the text or the list they are called on back, or one like it. */
const KEEPS = new Set(['trim', 'toUpperCase', 'toLowerCase', 'replace', 'replaceAll', 'join', 'filter', 'slice', 'concat', 'toString'])
/** Calls that hand each thing of the list they are called on to a function. */
const HANDS_ON = new Set(['map', 'flatMap', 'filter', 'forEach'])
const { SyntaxKind } = ts
/** The types whose `message` says what went wrong: `Error`, the bridge's `CallError`. */
const FAILS = /Error$/
const MESSAGE = 'What a failure or the computer says'
const ID = "The computer's own word for a status or kind"
/** What a field says that no source gives a text: it is told only in a place of a phrase whose words are translated too. */
const SENT = 'What the computer sends'
const EITHER = new Set([SyntaxKind.QuestionQuestionToken, SyntaxKind.BarBarToken])
/** The fields that hold what someone or something is called. */
const NAMES = /^(?:name|\w+Name)$/
/** The files whose texts nobody reads in the app. */
const UNCHECKED = /\.(?:test|spec)\.tsx?$|\/(?:demo|test-support|e2e)\//

export const interfaceText = {
  meta: { type: 'problem', schema: [] },
  create(context) {
    return {
      Program() {
        const { program } = context.sourceCode.parserServices
        const file = program.getSourceFile(context.filename)
        if (!read.has(program)) read.set(program, new Texts(program).findings())
        for (const [node, message] of read.get(program)) {
          if (node.getSourceFile() !== file) continue
          context.report({ loc: { start: context.sourceCode.getLocFromIndex(node.getStart(file)), end: context.sourceCode.getLocFromIndex(node.end) }, message })
        }
      },
    }
  },
}

/** What was found in each program, for the next of its files. */
const read = new WeakMap()

export class Texts {
  constructor(program) {
    this.checker = program.getTypeChecker()
    // No JSON is linted, so its texts (every phrase of ten catalogs) aren't looked up.
    this.files = program.getSourceFiles().filter((file) => checked(file) && !file.fileName.endsWith('.json'))
    this.used = new Map()
    this.maps = new Map()
    this.fields = this.written()
  }

  /**
   * What the objects written in the sources give each field of a type: `{ title: 'Rename' }` for the `title` of `MenuItem`,
   * wherever that is wanted: written there, made by a `map`, or a constant that goes there. What each `Map` is given
   * (`failed.set(id, message)`) goes into `maps`.
   */
  written() {
    const fields = new Map()
    const add = (type, name, value) => {
      for (const one of type.isUnion() ? type.types : [type]) {
        const field = this.checker.getPropertyOfType(one, name)?.valueDeclaration
        if (field && ts.isPropertySignature(field) && !NAMES.test(name)) fields.set(field, (fields.get(field) ?? new Set()).add(value))
      }
    }
    const visit = (node) => {
      const map = ts.isCallExpression(node) && called(node) === 'set' && node.arguments.length === 2 && this.mapOf(node)
      if (map) this.maps.set(map, [...(this.maps.get(map) ?? []), node.arguments[1]])
      const wanted = given(node) && this.checker.getContextualType(node)
      if (wanted && ts.isObjectLiteralExpression(node)) {
        for (const { name, initializer } of node.properties) if (initializer) add(wanted, name.getText(), initializer)
      } else if (wanted) {
        const made = this.checker.getTypeAtLocation(node)
        const [from, to] = [made, wanted].map((type) => this.checker.getNonNullableType(this.checker.getIndexTypeOfType(type, ts.IndexKind.Number) ?? type))
        for (const { name, valueDeclaration: own } of from.isUnion() ? [] : from.getProperties()) {
          if (own && ts.isPropertyAssignment(own)) add(to, name, own.initializer)
        }
      }
      ts.forEachChild(node, visit)
    }
    this.files.forEach(visit)
    return fields
  }

  /** What is shown that isn't translated, and what the translator is given that no catalog has: a `Map` of nodes to what is wrong. */
  findings() {
    const found = new Map()
    // What a message says is written nowhere, so it is told where it is shown.
    const add = (place, { node, words, said = words, unwritten }, wrong, fix) => {
      const at = unwritten === MESSAGE || !checked(node.getSourceFile()) ? place : node
      const shown = lineOf(at) === lineOf(place) ? '' : ` (${lineOf(place)})`
      if ((unwritten || worded(said)) && !found.has(at)) found.set(at, `${unwritten ?? quoted(said)} ${wrong}${shown}: ${fix} ${GUIDE}.`)
    }
    const untranslated = (texts, place) => texts.forEach((one) => add(place, one, 'is shown untranslated', 'give it to tr()'))
    const missing = (texts, place) => texts.flatMap((one) => (one.unwritten ? [] : phrases.missing(one))).forEach((one) => add(place, one, 'is in no catalog', 'add it to every one'))
    const visit = (node) => {
      for (const { name, initializer: value = name } of ts.isCallExpression(node) ? this.fills(node) : []) {
        if (this.said(value).some(({ unwritten }) => unwritten)) untranslated([{ node: value, words: HOLE, unwritten: `What fills {${name.getText()}}` }], value)
      }
      for (const [text, end] of ts.isCallExpression(node) ? this.handed(node) : [[node, this.shown(node)]]) {
        if (end === 'raw') untranslated(this.texts(text), text)
        if (end === 'translated') missing(this.texts(text), text)
      }
      if (whole(node)) missing(this.texts(node).filter(({ words, sentence: said = words }) => sentence(said)), node)
      ts.forEachChild(node, visit)
    }
    this.files.forEach(visit)
    return found
  }

  /**
   * What a phrase that is translated by then is filled with, `fill(tr('Not here: {reason}'), { reason })`, at the places whose
   * words are translated too: the translator has to get those, or the sentence they fill in.
   */
  fills(call) {
    const [template, values] = call.arguments
    if (called(call) !== 'fill' || !template || !ts.isCallExpression(template) || !TRANSLATORS.has(called(template))) return []
    return this.literals(values, ts.isObjectLiteralExpression).flatMap(({ properties }) => properties.filter(({ name }) => name && TRANSLATED.has(name.getText())))
  }

  /** What becomes of each thing a call is given: the translator looks its text up, one of ours does what it does with it. */
  handed(call) {
    if (TRANSLATORS.has(called(call))) return call.arguments.slice(0, 1).map((text) => [text, 'translated'])
    const made = call.arguments.length ? this.checker.getResolvedSignature(call)?.declaration : undefined
    if (!made?.body || made.getSourceFile().isDeclarationFile) return []
    return call.arguments.flatMap((given, i) => {
      const name = made.parameters[i]?.name
      if (!name || !ts.isIdentifier(name) || ts.isFunctionLike(given)) return []
      if (!this.used.has(name)) this.used.set(name, undefined).set(name, this.ends(made.body, name))
      return [[given, this.used.get(name)]]
    })
  }

  /** What becomes of what a JSX text, child or attribute, or an option of Electron's, says: shown as it is (`raw`), `translated`, or neither. */
  shown(node) {
    if (ts.isPropertyAssignment(node) && OPTION.test(node.name.getText()) && OPTIONS.test(this.checker.getContextualType(node.parent)?.symbol?.name)) return 'raw'
    if (ts.isJsxText(node)) return this.placed(node.parent, 'children')
    if (ts.isJsxExpression(node) && (ts.isJsxElement(node.parent) || ts.isJsxFragment(node.parent))) return this.placed(node.parent, 'children')
    if (ts.isJsxAttribute(node) && node.initializer) return this.placed(node.parent.parent, node.name.getText())
    return undefined
  }

  placed(element, prop) {
    if (ts.isJsxFragment(element)) return 'raw'
    const opening = ts.isJsxElement(element) ? element.openingElement : element
    const tag = opening.tagName.getText()
    if (/^[a-z]/.test(tag)) return onElement(prop, tag)
    const component = this.checker.getResolvedSignature(opening)?.declaration
    // A library's component shows its children, and its element gets the attributes.
    if (!component?.body || component.getSourceFile().isDeclarationFile) return onElement(prop)
    return this.use(component, prop)
  }

  /** What a component does with a prop. */
  use(component, prop) {
    if (!this.used.has(component)) this.used.set(component, new Map())
    const used = this.used.get(component)
    if (!used.has(prop)) {
      used.set(prop, undefined) // A component that draws itself.
      const given = component.parameters[0]?.name
      const taken = given && ts.isObjectBindingPattern(given) ? given.elements : []
      const own = taken.find((one) => (one.propertyName ?? one.name).getText() === prop)
      const all = taken.find((one) => one.dotDotDotToken)?.name ?? given
      if (own) used.set(prop, this.ends(component.body, own.name))
      else if (all && ts.isIdentifier(all)) used.set(prop, this.among(component.body, all, prop))
    }
    return used.get(prop)
  }

  /** What becomes of a name in a body. */
  ends(body, name) {
    return worst(this.uses(body, name).map((node) => this.end(node, body)))
  }

  /** What becomes of one of the props a name holds: `<div {...rest}>`, `props.title`. */
  among(body, name, prop) {
    return worst(this.uses(body, name).map(({ parent }) => {
      if (ts.isJsxSpreadAttribute(parent)) return this.placed(parent.parent.parent, prop)
      return ts.isPropertyAccessExpression(parent) && parent.name.text === prop ? this.end(parent, body) : undefined
    }))
  }

  /** Where a body uses a name. */
  uses(body, name) {
    const symbol = this.checker.getSymbolAtLocation(name)
    return nodes(body, (node) => ts.isIdentifier(node) && node.text === name.text && node !== name && this.symbolOf(node) === symbol)
  }

  /** What becomes of the value of an expression. */
  end(node, body) {
    const { parent } = node
    if (ts.isParenthesizedExpression(parent) || ts.isAsExpression(parent) || ts.isNonNullExpression(parent) || ts.isTemplateSpan(parent) || ts.isTemplateExpression(parent)) return this.end(parent, body)
    if (ts.isConditionalExpression(parent) && node !== parent.condition) {
      // `typeof icon === 'string' ? <Icon name={icon} /> : icon`: there it is an element.
      if (node === parent.whenFalse && parent.condition.getText() === `typeof ${node.getText()} === 'string'`) return undefined
      const other = node === parent.whenTrue ? parent.whenFalse : parent.whenTrue
      return ts.isCallExpression(other) && TRANSLATORS.has(called(other)) && other.arguments[0]?.getText() === node.getText() ? 'translated' : this.end(parent, body)
    }
    if (ts.isBinaryExpression(parent)) {
      const { kind } = parent.operatorToken
      return EITHER.has(kind) || kind === SyntaxKind.PlusToken || (kind === SyntaxKind.AmpersandAmpersandToken && node === parent.right) ? this.end(parent, body) : undefined
    }
    if (ts.isCallExpression(parent)) return node === parent.arguments[0] && TRANSLATORS.has(called(parent)) ? 'translated' : undefined
    if (ts.isVariableDeclaration(parent) && ts.isIdentifier(parent.name)) return this.ends(body, parent.name)
    if (ts.isShorthandPropertyAssignment(parent) || (ts.isPropertyAssignment(parent) && node === parent.initializer)) return this.kept(parent, body)
    if (ts.isJsxExpression(parent)) return this.shown(ts.isJsxAttribute(parent.parent) ? parent.parent : parent)
    return undefined
  }

  /** What becomes of what a body keeps in an object: `last.current = { title }`, then `last.current.title`. */
  kept(property, body) {
    const uses = nodes(body, (node) => ts.isPropertyAccessExpression(node) && node.name.text === property.name.getText() && this.checker.getSymbolAtLocation(node)?.declarations?.includes(property))
    return worst(uses.map((node) => this.end(node, body)))
  }

  symbolOf(node) {
    // `{ title }` names both the property it makes and the value it takes.
    return ts.isShorthandPropertyAssignment(node.parent) ? this.checker.getShorthandAssignmentValueSymbol(node.parent) : this.checker.getSymbolAtLocation(node)
  }

  /** The strings an expression comes down to with nothing translating them, `[{ node, words, sentence? }]`; what no source writes is told in `unwritten`. */
  texts(node) {
    return this.said(node).filter(({ unwritten }) => unwritten !== SENT)
  }

  /** The same, with what the computer sends (`SENT`). */
  said(node, seen = new Set()) {
    if (!node || seen.has(node)) return []
    seen.add(node)
    const each = (nodes) => nodes.flatMap((one) => this.said(one, seen))
    if (ts.isJsxText(node)) return [{ node, words: node.text.replace(/\s+/g, ' ').trim() }]
    if (ts.isStringLiteralLike(node)) return [{ node, words: node.text }]
    const id = capitalized(node)
    if (id) return this.capitals(node, id)
    const parts = pieces(node)
    if (parts) return this.filled(node, parts, seen)
    if (ts.isJsxAttribute(node) || ts.isPropertyAssignment(node)) return each([node.initializer])
    if (ts.isJsxExpression(node) || ts.isSpreadElement(node) || wraps(node)) return each([node.expression])
    if (ts.isConditionalExpression(node)) return each(chosen([node.whenTrue, node.whenFalse]))
    if (ts.isArrayLiteralExpression(node)) return each(node.elements)
    if (ts.isBinaryExpression(node)) return this.either(node, each)
    if (ts.isCallExpression(node)) return this.answered(node, each)
    if (ts.isElementAccessExpression(node)) return each(this.table(node.expression))
    if (ts.isIdentifier(node) || ts.isPropertyAccessExpression(node)) return this.named(node, each)
    return []
  }

  /** A sentence with its places as holes, and what fills them, each with the `sentence` it makes there. */
  filled(node, parts, seen) {
    const said = (from, to) => parts.slice(from, to).map((part) => (typeof part === 'string' ? part : HOLE)).join('')
    return [{ node, words: said() }, ...parts.flatMap((part, i) => (typeof part === 'string' ? [] : this.said(part, seen).map((one) => (
      { ...one, sentence: said(0, i) + (one.sentence ?? one.words) + said(i + 1) }))))]
  }

  /** The words made of each id that `id` can be by its type, or that some are where it is any string. */
  capitals(node, id) {
    const type = this.checker.getTypeAtLocation(id)
    const ids = (type.isUnion() ? type.types : [type]).filter((one) => one.isStringLiteral())
    return ids.length ? ids.map(({ value }) => ({ node, words: value.charAt(0).toUpperCase() + value.slice(1) })) : [{ node, words: HOLE, unwritten: 'An id with a capital' }]
  }

  either({ left, right, operatorToken: { kind } }, each) {
    if (kind === SyntaxKind.AmpersandAmpersandToken) return each([right])
    return EITHER.has(kind) ? each(chosen([left, right])) : []
  }

  /** What a call gives back. */
  answered(node, each) {
    const name = called(node)
    if (TRANSLATORS.has(name) || SPEAKS.has(name)) return []
    if (name === 'String') return each(node.arguments)
    if (name === 'fill') {
      const places = this.literals(node.arguments[1], ts.isObjectLiteralExpression).flatMap(({ properties }) => properties)
      const translated = new Set(this.fills(node))
      // What the computer sends is told at the place it fills in, not again where the sentence is shown.
      return [...each([node.arguments[0]]), ...places.flatMap((place) => each([place]).filter(({ unwritten }) => !unwritten || !translated.has(place)))]
    }
    if (ts.isPropertyAccessExpression(node.expression) && KEEPS.has(name)) return each([node.expression.expression])
    if (name === 'get') return each(this.maps.get(this.mapOf(node)) ?? [])
    const made = this.checker.getResolvedSignature(node)?.declaration
    if (!made?.body || made.getSourceFile().isDeclarationFile) return []
    return each([...(this.rewords(made) ? node.arguments.slice(0, 1) : []), ...chosen(returned(made))])
  }

  /** Whether a function gives a text it takes back in another form (`messagePreview(text)`), with no translator on the way. */
  rewords(made) {
    const [taken, other] = made.parameters
    if (other || !REWORDED.has(taken?.name.getText()) || !this.isText(taken) || !made.type || !this.isText(made.type)) return false
    return !nodes(made.body, (node) => ts.isCallExpression(node) && TRANSLATORS.has(called(node))).length
  }

  named(node, each) {
    const name = ts.isPropertyAccessExpression(node) ? node.name.text : node.text
    const made = this.declared(node)
    if (KEEPS_MESSAGE.test(name) && this.isText(node) && !(made && ts.isVariableDeclaration(made) && translated(made.initializer))) return [{ node, words: HOLE, unwritten: MESSAGE }]
    if (made && ts.isGetAccessorDeclaration(made)) return each(chosen(returned(made)))
    if (KEEPS_ID.test(name) && ts.isPropertyAccessExpression(node) && this.isText(node)) return [{ node, words: HOLE, unwritten: ID }]
    const said = made ? each(this.held(made)) : []
    if (made) return said.length || !ts.isPropertySignature(made) || !this.isText(node) ? said : [{ node, words: HOLE, unwritten: SENT }]
    return name === 'message' && ts.isPropertyAccessExpression(node) && FAILS.test(this.ownerOf(node)) ? [{ node, words: HOLE, unwritten: MESSAGE }] : []
  }

  /** Whether an expression is a string, a list of them, or none. */
  isText(node) {
    const type = this.checker.getNonNullableType(this.checker.getTypeAtLocation(node))
    const one = this.checker.isArrayType(type) ? this.checker.getTypeArguments(type)[0] : type
    return Boolean(one.flags & ts.TypeFlags.StringLike)
  }

  /** What a value holds: what it starts as and, for one that changes, each thing it is set to. */
  held(made) {
    if (ts.isPropertySignature(made)) return [...(this.fields.get(made) ?? [])]
    if (ts.isPropertyDeclaration(made)) return [made.initializer, ...assigned(made)]
    if (ts.isParameter(made)) return [made.initializer, ...handedTo(made)]
    return ts.isBindingElement(made) ? [made.initializer, ...this.taken(made)] : [made.initializer]
  }

  /** What a pattern takes out of what it takes apart: `const [icon, label] = PAIRS[state]`, `const { label } = LABELS[state]`. */
  taken(made) {
    const place = made.parent.elements.indexOf(made)
    if (ts.isObjectBindingPattern(made.parent)) {
      const from = this.checker.getPropertyOfType(this.checker.getTypeAtLocation(made.parent), (made.propertyName ?? made.name).getText())?.valueDeclaration
      return from && (ts.isPropertyAssignment(from) || ts.isPropertySignature(from)) && checked(from.getSourceFile()) ? this.held(from) : []
    }
    const state = made.parent.parent.initializer
    if (!state) return []
    if (!ts.isCallExpression(state) || called(state) !== 'useState') return this.literals(state, ts.isArrayLiteralExpression).map(({ elements }) => elements[place])
    const [value, set] = made.parent.elements
    if (value !== made) return []
    const body = ts.findAncestor(made, ts.isFunctionLike)?.body
    const given = set?.name && body ? this.uses(body, set.name).flatMap(({ parent }) => (ts.isCallExpression(parent) && parent.arguments[0] ? [parent.arguments[0]] : [])) : []
    return [state.arguments[0], ...given].flatMap((one) => (one && ts.isFunctionLike(one) ? returned(one) : [one]))
  }

  /** The lists, or the objects, written out that an expression can be. */
  literals(node, is) {
    if (!node) return []
    if (is(node)) return [node]
    const each = (nodes) => nodes.flatMap((one) => this.literals(one, is))
    if (wraps(node)) return each([node.expression])
    if (ts.isConditionalExpression(node)) return each([node.whenTrue, node.whenFalse])
    if (ts.isElementAccessExpression(node)) return each(this.table(node.expression))
    const made = ts.isIdentifier(node) || ts.isPropertyAccessExpression(node) ? this.declared(node) : undefined
    return made ? each(this.held(made)) : []
  }

  /** The values of an object written out, there or where it is declared. */
  table(node) {
    const bare = ts.isParenthesizedExpression(node) ? node.expression : node
    return entries(ts.isIdentifier(bare) || ts.isPropertyAccessExpression(bare) ? this.declared(bare)?.initializer : bare)
  }

  /** Where the `Map` a call reads or sets is written. */
  mapOf({ expression }) {
    return ts.isPropertyAccessExpression(expression) ? this.declared(expression.expression) : undefined
  }

  /** The type a member is read off, by its name. */
  ownerOf(node) {
    return this.checker.getSymbolAtLocation(node)?.valueDeclaration?.parent.name?.text ?? ''
  }

  /** Where a constant, a property or a getter is written. */
  declared(node) {
    let symbol = this.symbolOf(node)
    if (symbol && symbol.flags & ts.SymbolFlags.Alias) symbol = this.checker.getAliasedSymbol(symbol)
    const made = symbol?.valueDeclaration
    return made && !made.getSourceFile().isDeclarationFile ? made : undefined
  }
}

/** Whether what a file says is read in the app. */
const checked = ({ isDeclarationFile, fileName }) => !isDeclarationFile && !UNCHECKED.test(fileName)

/** Where a node stands: `ChatRows.tsx:12`. */
const lineOf = (node) => `${basename(node.getSourceFile().fileName)}:${node.getSourceFile().getLineAndCharacterOfPosition(node.getStart()).line + 1}`

/** The nodes in `root` that are `wanted`. */
function nodes(root, wanted) {
  const found = []
  const visit = (node) => {
    if (wanted(node)) found.push(node)
    ts.forEachChild(node, visit)
  }
  visit(root)
  return found
}

/** Whether a node is an expression with something written around it that changes nothing: `(a)`, `a!`, `a as B`. */
const wraps = (node) => ts.isParenthesizedExpression(node) || ts.isAsExpression(node) || ts.isSatisfiesExpression(node) || ts.isNonNullExpression(node)

/** Of the ends a text comes to, the one to tell: shown as it is anywhere counts. */
const worst = (ends) => ends.find((end) => end === 'raw') ?? ends.find((end) => end === 'translated')

/** What an element of the page does with an attribute. A `<code>` holds what is typed as it is. */
const onElement = (prop, tag) => (tag !== 'code' && (prop === 'children' || SHOWN.test(prop)) ? 'raw' : undefined)

/** The name a call calls: `tr` of `tr(…)` and of `props.tr(…)`. */
const called = ({ expression }) => (ts.isPropertyAccessExpression(expression) ? expression.name.text : ts.isIdentifier(expression) ? expression.text : undefined)

/** The sides of a choice that say something: where one gives the translator what another shows as it is, that is meant. */
function chosen(sides) {
  const translated = sides.flatMap((side) => (ts.isCallExpression(side) && TRANSLATORS.has(called(side)) ? [side.arguments[0]?.getText()] : []))
  return sides.filter((side) => !translated.includes(side.getText()))
}

/** The list whose things a function is handed: `notes` for the `note` of `notes.map((note) => …)`. */
function handedTo({ parent: made, parent: { parent: call } }) {
  return ts.isCallExpression(call) && ts.isPropertyAccessExpression(call.expression) && HANDS_ON.has(called(call)) && call.arguments[0] === made ? [call.expression.expression] : []
}

/** Whether an expression is what the translator gives, or nothing. */
const translated = (node) => (ts.isConditionalExpression(node) ? translated(node.whenTrue) && translated(node.whenFalse)
  : ts.isCallExpression(node) ? TRANSLATORS.has(called(node)) : ["''", 'null', 'undefined'].includes(node.getText()))

/** What a class sets one of its own properties to. */
function assigned(property) {
  return nodes(property.parent, (node) => ts.isBinaryExpression(node) && node.operatorToken.kind === SyntaxKind.EqualsToken && ts.isPropertyAccessExpression(node.left)
    && node.left.expression.kind === SyntaxKind.ThisKeyword && node.left.name.text === property.name.text).map(({ right }) => right)
}

/** What a function returns. */
function returned({ body }) {
  if (!ts.isBlock(body)) return [body]
  const found = []
  const visit = (node) => {
    if (ts.isReturnStatement(node) && node.expression) found.push(node.expression)
    else if (!ts.isFunctionLike(node)) ts.forEachChild(node, visit)
  }
  ts.forEachChild(body, visit)
  return found
}

/** What `` `Add ${name}` `` and `'Add ' + name` are put together from, strings and expressions, or undefined for anything else. */
function pieces(node) {
  if (ts.isTemplateExpression(node)) return [node.head.text, ...node.templateSpans.flatMap(({ expression, literal }) => [expression, literal.text])]
  if (!ts.isBinaryExpression(node) || node.operatorToken.kind !== SyntaxKind.PlusToken) return undefined
  return [node.left, node.right].flatMap((side) => (ts.isStringLiteralLike(side) ? [side.text] : pieces(side) ?? [side]))
}

/** The id that an expression writes with a capital, `id[0].toUpperCase() + id.slice(1)`, or undefined for anything else. */
const capitalized = (node) => (ts.isBinaryExpression(node) && /^([\w.]+)(?:\[0\]!?|\.charAt\(0\))\.toUpperCase\(\) \+ \1\.slice\(1\)$/.test(node.getText()) ? node.right.expression.expression : undefined)

/** Whether a node is an object, or stands where one is handed on: in a call, an attribute or another object, or given back. */
const given = (node) => ts.isObjectLiteralExpression(node) || ((ts.isIdentifier(node) || ts.isCallExpression(node) || ts.isPropertyAccessExpression(node))
  && ((ts.isCallExpression(node.parent) && node.parent.arguments.includes(node)) || ts.isJsxExpression(node.parent) || ts.isArrowFunction(node.parent) || ts.isReturnStatement(node.parent)
    || (ts.isPropertyAssignment(node.parent) && node.parent.initializer === node)))

/** Whether a node is a text of its own, not a part of one that `+` puts together. */
const whole = (node) => (ts.isStringLiteralLike(node) || pieces(node) !== undefined) && !(ts.isBinaryExpression(node.parent) && node.parent.operatorToken.kind === SyntaxKind.PlusToken)

/** The values of an object written out: `LABELS[state]` is one of them. */
function entries(node) {
  const object = node && (ts.isAsExpression(node) || ts.isSatisfiesExpression(node)) ? node.expression : node
  return object && ts.isObjectLiteralExpression(object) ? object.properties.flatMap((one) => (ts.isPropertyAssignment(one) ? [one.initializer] : [])) : []
}
