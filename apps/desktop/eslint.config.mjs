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
// spinner, a <progress> or a pulsing dot. Controls.tsx owns Spinner and the determinate bars, disabling these on those lines.
const loading = "Loading draws Spinner (components/Controls.tsx), the app's thinking orb; a working or needs-you mark is WorkDot (views/chat/WorkMark.tsx) or ThinkingOrb; determinate progress is ProgressRing or ProgressBar. Never a system, CSS-animated or hand-made spinner or a pulsing dot."
// A class word (hyphen-separated parts count, so `thread-spinner` and `animate-spin` match).
const loadingClass = '/(^|[\\s-])(spin|spinner|spinning|pulse|pulsing|loader|throbber)([\\s-]|$)/'
// A string compared inside the className expression (`kind === 'loader'`) is a value, not a class.
const asClass = ':not(BinaryExpression > Literal)'
const loadingRules = [
  { selector: `JSXAttribute[name.name='className'] Literal[value=${loadingClass}]${asClass}`, message: loading },
  { selector: `JSXAttribute[name.name='className'] TemplateElement[value.raw=${loadingClass}]`, message: loading },
  { selector: "JSXOpeningElement[name.name='progress']", message: loading },
  { selector: "JSXAttribute[name.name='role'] Literal[value='progressbar']", message: loading },
]
// Packages only: the renderer's own modules (a components/Spinner.tsx) and skeleton libraries pass.
const spinnerLibraries = { regex: '^(?![./])(.*(spinner|spinkit)|react-loading$|spin\\.js$|@mui/material/(Circular|Linear)Progress)', message: loading }
const noFetch = 'Views and components hold no I/O: put the call in a store (src/renderer/store/) and render its state.'
// A fixed sleep in an e2e spec waits for a state on time alone: long enough on this Mac, too short on a loaded CI runner.
const fixedSleep = {
  selector: "CallExpression[callee.property.name='waitForTimeout']",
  message: "Wait for the condition, not a time: expect(locator).toHave…, expect.poll, expect(…).toPass, or animationsDone(locator) / frames(page, n) from e2e/sandbox.ts (docs/guides/test-stack.md#flaky-specs). Only a check that something does NOT happen within a time, or a duration the app itself needs, sleeps: disable the line with a \"-- reason\".",
}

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
    files: ['e2e/**/*.ts'],
    languageOptions: { parser: tseslint.parser },
    linterOptions: { reportUnusedDisableDirectives: 'error' },
    rules: {
      'no-restricted-syntax': ['error', fixedSleep],
    },
  },
  {
    files: ['src/renderer/**/*.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...emptyCatchRules, staticStyleRule, ...loadingRules],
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
