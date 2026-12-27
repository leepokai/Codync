// The design's values and text that stays in its box, as lints: docs/design/visual-language.md, docs/guides/clean-code.md#lint-rules.
import designValues from './tools/design-values-css.mjs'
import textFit from './tools/text-fit-css.mjs'

/** @type {import('stylelint').Config} */
export default {
  plugins: [designValues, textFit],
  // Every exception says why after " -- ", and one that no longer silences anything fails.
  reportDescriptionlessDisables: true,
  reportNeedlessDisables: true,
  reportInvalidScopeDisables: true,
  reportUnscopedDisables: true,
  rules: { 'codync/design-values': true, 'codync/text-fit': true },
  overrides: [
    // The island is a drawing over the screen: sized to the camera housing it grows from, black in both themes.
    { files: ['src/renderer/views/island/**/*.css'], rules: { 'codync/design-values': null } },
  ],
}
