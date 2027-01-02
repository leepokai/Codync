import { designValues } from './tools/design-values-tsx.mjs'
import { textFit } from './tools/text-fit-tsx.mjs'
import { interfaceText } from './tools/interface-text.mjs'
import { rendererControls } from './tools/renderer-controls.mjs'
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
const staleLanguage = {
  selector: "JSXExpressionContainer Identifier[name='trNow']",
  message: "trNow keeps the language it ran in, and choosing another in Settings doesn't draw this again: use `const tr = useTr()` (src/renderer/lib/use-language.ts).",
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
// The shared components replace the browser's own controls and dialogs (CLAUDE.md, UI controls).
const nativeControl = 'Use the shared components (src/renderer/components/): Dialog (Overlay.tsx) instead of alert / confirm / prompt or <dialog>, ChoicePicker / SegmentedChoice / DropdownMenu (Controls.tsx) instead of <select>.'
const nativeControlRules = [
  { selector: "JSXOpeningElement[name.name=/^(select|dialog|datalist)$/]", message: nativeControl },
]
// One codebase for macOS, Linux and Windows: the renderer asks the bridge, never the browser, which platform it runs on.
const platformFork = 'Branch on window.codync.platform (src/shared/ipc.ts), or move the difference into the main process; never a fork of a view.'
const platformNames = ['platform', 'userAgent', 'userAgentData']
// What the whole renderer may not touch. A later block's no-restricted-* options replace these, so it spreads them in.
const rendererGlobals = ['alert', 'confirm', 'prompt'].map((name) => ({ name, message: nativeControl }))
const rendererProperties = [
  ...['alert', 'confirm', 'prompt'].map((property) => ({ object: 'window', property, message: nativeControl })),
  ...platformNames.map((property) => ({ object: 'navigator', property, message: platformFork })),
  { object: 'process', property: 'platform', message: platformFork },
]
const rendererSyntax = [
  ...emptyCatchRules,
  // window.navigator.platform and globalThis.navigator.userAgent, which no-restricted-properties' `navigator` misses.
  { selector: `MemberExpression[property.name=/^(${platformNames.join('|')})$/][object.property.name='navigator']`, message: platformFork },
]
// Base UI is the components' behavior layer (focus, keyboard, dismissal, positioning, ARIA); views use the components.
const behaviorLayer = 'Use the shared components in src/renderer/components/ (Sheet, Dialog, AnchoredMenu, DropdownMenu, Switch, SegmentedChoice, TabChoice, ChipChoice, …), which build on Base UI (@base-ui/react).'
const baseUiOutsideComponents = { group: ['@base-ui/*', '@floating-ui/*'], message: `${behaviorLayer} Only src/renderer/components/ imports Base UI; add or extend a component there instead.` }
// Libraries docs/guides/clean-code.md#modules rules out for the desktop: they break the platform look or the store design.
const unwantedLibraries = [
  { group: ['zustand', 'zustand/*'], message: 'State lives in the Observable models in src/renderer/store/, not Zustand.' },
  { group: ['react-resizable-panels'], message: 'Split views size with the app\'s own layout (HStack / VStack and CSS); react-resizable-panels is not wanted on desktop.' },
  ...[
    ['shadcn', 'shadcn/*', '@shadcn/*', 'shadcn-ui'],
    ['@radix-ui/*', 'radix-ui'],
    ['tailwindcss', '@tailwindcss/*', 'tailwind-merge'],
    ['@headlessui/*', 'react-aria', 'react-aria-components', '@ariakit/*'],
  ].map((group) => ({ group, message: `${behaviorLayer} shadcn/ui, Radix, Tailwind and other headless kits are not wanted on desktop.` })),
]
// What no renderer file imports; files outside components/ also leave Base UI alone (baseUiOutsideComponents).
const rendererImports = [
  { group: ['**/main/**', '**/preload/**'], message: 'The renderer reaches the main process only through the window.codync bridge (src/shared/ipc.ts); shared code goes in src/shared/.' },
  spinnerLibraries,
  ...unwantedLibraries,
]
// Every disable says why after " -- ", so a silenced rule is a decision (docs/guides/clean-code.md#lint-rules).
const local = {
  rules: {
    'disable-reason': {
      meta: { type: 'problem', schema: [] },
      create(context) {
        return {
          Program() {
            for (const comment of context.sourceCode.getAllComments()) {
              if (/^\s*eslint-disable/.test(comment.value) && !/\s--\s*\S/.test(comment.value)) {
                context.report({ loc: comment.loc, message: 'Say why this rule is off: end the comment with " -- <reason>".' })
              }
            }
          },
        }
      },
    },
  },
}
const noFetch = 'Views and components hold no I/O: put the call in a store (src/renderer/store/) and render its state.'
// A fixed sleep in an e2e spec waits for a state on time alone: long enough on this Mac, too short on a loaded CI runner.
const fixedSleep = {
  selector: "CallExpression[callee.property.name='waitForTimeout']",
  message: "Wait for the condition, not a time: expect(locator).toHave…, expect.poll, expect(…).toPass, or animationsDone(locator) / frames(page, n) from e2e/sandbox.ts (docs/guides/test-stack/flaky.md). Only a check that something does NOT happen within a time, or a duration the app itself needs, sleeps: disable the line with a \"-- reason\".",
}

// Playwright captures an element taller or wider than the window by having Chromium lay the page out at the element's size.
const elementScreenshot = {
  selector: "CallExpression[callee.property.name='screenshot']:not([callee.object.name='page'])",
  message: 'Use shoot(locator, path) from e2e/sandbox.ts: locator.screenshot() resizes the app to an element that does not fit the window, and a stuck capture leaves it that size for the next specs (docs/guides/test-stack/flaky.md#flaky-screenshots).',
}

// A picture of another size than the window has Chromium resize the page to it first.
const clippedScreenshot = {
  selector: "CallExpression[callee.property.name='screenshot'] Property[key.name='clip']",
  message: 'Use shoot(locator, path) from e2e/sandbox.ts: a clip resizes the page to the part it shows, and a capture that then gets no frame never returns (docs/guides/test-stack/flaky.md#flaky-screenshots).',
}

// Playwright ends the wait at the first truthy value, and the promise an async function returns is one: the Mac update check
// asked for the install before there was an update, and three runs in four failed.
const asyncWait = {
  selector: "CallExpression[callee.property.name='waitForFunction'][arguments.0.async=true]",
  message: "waitForFunction takes the promise of an async function for a yes and never waits: use expect.poll(() => page.evaluate(async () => …)) in a spec, until(…) from tools/until.mjs in a script.",
}

export default defineConfig([
  { ignores: ['out/**', 'dist/**', 'release/**', 'node_modules/**', 'test-results/**'] },
  {
    plugins: { local },
    rules: { 'local/disable-reason': 'error' },
  },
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
      'no-restricted-syntax': ['error', fixedSleep, elementScreenshot, clippedScreenshot, asyncWait],
    },
  },
  {
    files: ['tools/**/*.mjs'],
    rules: { 'no-restricted-syntax': ['error', asyncWait] },
  },
  {
    files: ['src/main/**/*.ts', 'src/preload/**/*.ts'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [{ group: ['**/renderer/**'], message: 'The main process never imports renderer code: move what both need into src/shared/.' }] }],
      'no-restricted-properties': ['error', { object: 'shell', property: 'openExternal', message: "Open it with openOutside (src/main/headless.ts): a headless e2e run must not open a page in this computer's browser." }],
    },
  },
  {
    files: ['src/renderer/**/*.{ts,tsx}'],
    plugins: { codync: { rules: { 'renderer-controls': rendererControls } } },
    rules: {
      'codync/renderer-controls': 'error',
      'no-restricted-imports': ['error', { patterns: rendererImports }],
      'no-restricted-globals': ['error', ...rendererGlobals],
      'no-restricted-properties': ['error', ...rendererProperties],
      'no-restricted-syntax': ['error', ...rendererSyntax],
    },
  },
  {
    // The design's values in the views, as Stylelint checks them in the stylesheets. The island is a drawing over the
    // screen, sized to the camera housing it grows from; the demo's data is content, not styling.
    files: ['src/renderer/**/*.tsx'],
    ignores: ['src/renderer/views/island/**', 'src/renderer/demo/**'],
    plugins: { design: { rules: { values: designValues } } },
    rules: { 'design/values': 'error' },
  },
  {
    // A text an inline style keeps on its line, as Stylelint checks the stylesheets; the island is no exception.
    files: ['src/renderer/**/*.tsx'],
    ignores: ['src/renderer/demo/**'],
    plugins: { layout: { rules: { 'text-fit': textFit } } },
    rules: { 'layout/text-fit': 'error' },
  },
  {
    // Text that would stay English: the types say what a constant, a function or a component's prop does with it. The
    // demo tells its story in English.
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/**/*.test.ts', 'src/shared/test-support/**', 'src/renderer/demo/**'],
    languageOptions: { parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname } },
    plugins: { interface: { rules: { text: interfaceText } } },
    rules: { 'interface/text': 'error' },
  },
  {
    // A promise nobody awaits or catches ends as an unhandled rejection report: await it, return it, `.catch` it, or
    // mark it `void` where dropping its result is safe.
    files: ['src/renderer/**/*.{ts,tsx}'],
    ignores: ['src/renderer/**/*.test.ts'],
    languageOptions: { parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname } },
    plugins: { '@typescript-eslint': tseslint.plugin },
    rules: { '@typescript-eslint/no-floating-promises': 'error' },
  },
  {
    files: ['src/renderer/**/*.{ts,tsx}'],
    ignores: ['src/renderer/components/**'],
    rules: {
      'no-restricted-imports': ['error', { patterns: [...rendererImports, baseUiOutsideComponents] }],
    },
  },
  {
    files: ['src/renderer/**/*.tsx'],
    rules: {
      'no-restricted-syntax': ['error', ...rendererSyntax, staticStyleRule, staleLanguage, ...loadingRules, ...nativeControlRules],
    },
  },
  {
    files: ['src/renderer/views/**/*.tsx', 'src/renderer/components/**/*.tsx'],
    rules: {
      'no-restricted-globals': ['error', ...rendererGlobals, { name: 'fetch', message: noFetch }],
      'no-restricted-properties': ['error', ...rendererProperties, { object: 'window', property: 'fetch', message: noFetch }, { object: 'globalThis', property: 'fetch', message: noFetch }],
    },
  },
])
