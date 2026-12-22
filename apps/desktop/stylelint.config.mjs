// The design's values as a lint: docs/design/visual-language.md, docs/guides/clean-code.md#lint-rules.
import designValues from './tools/design-values.mjs'

/** @type {import('stylelint').Config} */
export default {
  plugins: [designValues],
  // Every exception says why after " -- ", and one that no longer silences anything fails.
  reportDescriptionlessDisables: true,
  reportNeedlessDisables: true,
  reportInvalidScopeDisables: true,
  reportUnscopedDisables: true,
  rules: { 'codync/design-values': true },
}
