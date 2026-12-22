// The design's values as a lint: docs/design/visual-language.md, docs/guides/clean-code.md#lint-rules.
import designValues from './tools/design-values-css.mjs'

/** @type {import('stylelint').Config} */
export default {
  plugins: [designValues],
  // Every exception says why after " -- ", and one that no longer silences anything fails.
  reportDescriptionlessDisables: true,
  reportNeedlessDisables: true,
  reportInvalidScopeDisables: true,
  reportUnscopedDisables: true,
  rules: { 'codync/design-values': true },
  overrides: [
    // The island is a drawing over the screen: sized to the camera housing it grows from, black in both themes.
    { files: ['src/renderer/views/island/**/*.css'], rules: { 'codync/design-values': null } },
  ],
}
