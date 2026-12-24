// Text stays inside its box: a line ends in "…" by the one class made for it, or it wraps. Whatever a view writes for
// itself to keep a text on its line lies over its neighbours sooner or later (docs/guides/desktop-styles.md#text-that-fits).
// text-fit-css.mjs checks the stylesheets with it (Stylelint), text-fit-tsx.mjs the inline styles (ESLint).
const SHORTENED = 'the class `truncate` (`<Text truncate>`: one line that ends in "…", gives way in stacks of stacks and tells the whole text on hover)'

/** What a declaration does to a text's box, or nothing: `scrolls` says its rule lets the text be scrolled. */
export function problem(property, value, scrolls) {
  if (/^(white-space|text-wrap|text-wrap-mode)$/.test(property) && /(^|\s)nowrap(\s|$)/.test(value)) {
    return `A text that may not wrap sticks out of its box once its words are longer. Use ${SHORTENED}, or let it wrap, as buttons, errors and what someone approves do.`
  }
  if (property === 'white-space' && value === 'pre' && !scrolls) {
    return 'Lines kept as they are stick out of their box: write `pre-wrap`, or let the same rule scroll them (`overflow-x: auto`).'
  }
  if (property === 'text-overflow') return `An "…" of a view's own needs a line that may not wrap, which pushes its neighbours out of their box. Use ${SHORTENED}.`
  if (/^(-webkit-)?line-clamp$/.test(property)) return `Use \`<Text lines={…}>\`, or the class \`line-clamp\` with \`--lines\` here: they tell the whole text on hover. For one line, ${SHORTENED}.`
  return undefined
}
