// Rules an agent would otherwise have to remember from CLAUDE.md. Each message says what to do instead.
import { defineConfig } from 'eslint/config'
import tseslint from 'typescript-eslint'

const emptyCatch = 'An empty catch swallows the error: handle it, rethrow it with context or log it. If dropping it is safe, disable this line with a "-- reason".'
const emptyCatchRules = [
  { selector: 'CatchClause > BlockStatement[body.length=0]', message: emptyCatch },
  { selector: "CallExpression[callee.property.name='catch'] > ArrowFunctionExpression > BlockStatement[body.length=0]", message: emptyCatch },
]
// Fixed values: literals, negative numbers and template strings with nothing filled in; a spread passes runtime styles on.
const fixedValue = ":not([value.type='Literal']):not([value.type='UnaryExpression'][value.argument.type='Literal']):not([value.type='TemplateLiteral'][value.expressions.length=0])"
const staticStyleRule = {
  selector: `JSXAttribute[name.name='style'] > JSXExpressionContainer > ObjectExpression:has(Property):not(:has(SpreadElement)):not(:has(Property${fixedValue}))`,
  message: 'A style with only fixed values belongs in a CSS class with theme tokens (docs/guides/desktop-styles.md); style={{}} is for values computed at runtime.',
}
// Loading and working marks are the app's own (docs/design/visual-language.md): never a system, CSS-animated or hand-made
// spinner, a <progress> or a pulsing dot. Controls.tsx owns Spinner and the determinate bars, so it is exempt.
const loading = "Loading draws Spinner (components/Controls.tsx), the app's thinking orb; a working or needs-you mark is WorkDot (views/chat/WorkMark.tsx) or ThinkingOrb; determinate progress is ProgressRing or ProgressBar. Never a system, CSS-animated or hand-made spinner or a pulsing dot."
const loadingClass = '/(^|\\s)(spin|spinner|spinning|animate-spin|animate-pulse|pulse|pulsing|loader|throbber)(\\s|$)/'
const loadingRules = [
  { selector: `JSXAttribute[name.name='className'] Literal[value=${loadingClass}]`, message: loading },
  { selector: `JSXAttribute[name.name='className'] TemplateElement[value.raw=${loadingClass}]`, message: loading },
  { selector: "JSXOpeningElement[name.name='progress']", message: loading },
  { selector: "JSXAttribute[name.name='role'][value.value='progressbar']", message: loading },
]
const spinnerLibraries = { group: ['*spinner*', '*spinners*', '*spinkit*', 'react-loader*', 'react-loading*', '@mui/material/CircularProgress', '@mui/material/LinearProgress'], message: loading }
const noFetch = 'Views and components hold no I/O: put the call in a store (src/renderer/store/) and render its state.'

export default defineConfig([
  { ignores: ['out/**', 'dist/**', 'release/**', 'node_modules/**'] },
  {
    files: ['src/**/*.{ts,tsx}'],
    languageOptions: { parser: tseslint.parser },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: {
      'no-restricted-syntax': ['error', ...emptyCatchRules],
    },
  },
  {
    files: ['src/renderer/**/*.tsx'],
    ignores: ['src/renderer/components/Controls.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...emptyCatchRules, staticStyleRule, ...loadingRules],
    },
  },
  {
    files: ['src/renderer/components/Controls.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...emptyCatchRules, staticStyleRule],
    },
  },
  {
    files: ['src/main/**/*.ts', 'src/preload/**/*.ts'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ group: ['**/renderer/**'], message: 'The main process never imports renderer code: move what both need into src/shared/.' }] }],
    },
  },
  {
    files: ['src/renderer/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ group: ['**/main/**', '**/preload/**'], message: 'The renderer reaches the main process only through the window.codync bridge (src/shared/ipc.ts); shared code goes in src/shared/.' }, spinnerLibraries] }],
    },
  },
  {
    files: ['src/renderer/views/**/*.tsx', 'src/renderer/components/**/*.tsx'],
    rules: {
      'no-restricted-globals': ['error', { name: 'fetch', message: noFetch }],
      'no-restricted-properties': ['error', { object: 'window', property: 'fetch', message: noFetch }, { object: 'globalThis', property: 'fetch', message: noFetch }],
    },
  },
])
