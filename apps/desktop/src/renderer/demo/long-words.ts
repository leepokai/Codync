import long from '../../../../../docs/reference/fixtures/long-words.json' with { type: 'json' }

/**
 * The story in long words: every name, title, path and command a person or an agent gave, as long as one could be. The
 * check that text stays inside its box (e2e/screenshots/text-fit.spec.ts) opens the screens on it. Which fields those
 * are and what is added is the same for every app (docs/reference/fixtures/long-words.json).
 */

/** What is added to a text of the field `key`; `undefined` where the text isn't one a person or an agent wrote. */
const added = (key: string) => [long.words, long.paths].find(({ fields }) => fields.includes(key))?.more

/** `text` with `more` at its end, before a file's ending: that says how the file opens. */
const lengthened = (text: string, more: string) => text.replace(/(\.[a-z]\w{1,3})?$/i, `${more}$1`)

/** `value` in long words, and back: a host is asked about things by the names it gave. */
export const inShortWords = <T>(value: T): T =>
  JSON.parse(JSON.stringify(value).replaceAll(long.words.more, '').replaceAll(long.paths.more, '')) as T

export function inLongWords<T>(value: T, key = ''): T {
  if (typeof value === 'string') {
    const more = added(key)
    return (more && value && !value.includes(more) ? lengthened(value, more) : value) as T
  }
  if (Array.isArray(value)) return value.map((item) => inLongWords(item as unknown, key)) as T
  if (value === null || typeof value !== 'object') return value
  // A map of texts (a conversation's counterparts) keeps the field's kind for its values.
  const inherits = key === 'counterparts'
  return Object.fromEntries(Object.entries(value).map(([name, item]) => [name, inLongWords(item as unknown, inherits ? key : name)])) as T
}
