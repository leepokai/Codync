import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const floatingCss = readFileSync(new URL('./floating-side-ask.css', import.meta.url), 'utf8')
const sideCss = readFileSync(new URL('./side-ask.css', import.meta.url), 'utf8')
const windowTsx = readFileSync(new URL('./FloatingSideAskWindow.tsx', import.meta.url), 'utf8')
const e2eSpec = readFileSync(new URL('../../../../e2e/side-ask.spec.ts', import.meta.url), 'utf8')

test('floating side-ask shell uses Apple liquid glass tokens and reduced-transparency fallback', () => {
  assert.match(floatingCss, /\.floating-side-ask\s*\{[^}]*background:\s*color-mix\(in\s+srgb,\s*var\(--frosted\)\s+72%,\s*transparent\);/s)
  assert.match(floatingCss, /\.floating-side-ask\s*\{[^}]*-webkit-backdrop-filter:\s*blur\(28px\)\s+saturate\(190%\);/s)
  assert.match(floatingCss, /\.floating-side-ask\s*\{[^}]*backdrop-filter:\s*blur\(28px\)\s+saturate\(190%\);/s)
  assert.doesNotMatch(floatingCss, /\.floating-side-ask\s*\{[^}]*\bborder:/s)
  assert.match(floatingCss, /--side-ask-glass-edge:\s*rgba\(255,\s*255,\s*255,\s*0\.34\)/)
  assert.match(floatingCss, /--side-ask-glass-glint:\s*rgba\(var\(--text-rgb\),\s*0\.1\)/)
  assert.match(floatingCss, /--side-ask-glass-sheen:\s*rgba\(255,\s*255,\s*255,\s*0\.2\)/)
  assert.match(floatingCss, /--side-ask-glass-sheen-soft:\s*rgba\(255,\s*255,\s*255,\s*0\.06\)/)
  assert.match(floatingCss, /--side-ask-glass-halo:\s*rgba\(255,\s*255,\s*255,\s*0\.16\)/)
  assert.match(floatingCss, /inset\s+0\s+1px\s+0\s+var\(--side-ask-glass-edge\)/)
  assert.match(floatingCss, /inset\s+0\s+-1px\s+0\s+var\(--side-ask-glass-glint\)/)
  assert.match(floatingCss, /box-shadow:[\s\S]*?0\s+18px\s+48px\s+rgba\(0,\s*0,\s*0,\s*0\.16\),[\s\S]*?0\s+4px\s+12px\s+rgba\(0,\s*0,\s*0,\s*0\.1\)/)

  // Only the floating shell owns backdrop-filter (plus its reduced-transparency override).
  const backdropLines = floatingCss.split('\n').filter((line) => line.includes('backdrop-filter:'))
  assert.equal(backdropLines.length, 4)
  assert.doesNotMatch(sideCss, /backdrop-filter:/)

  // Inner containers keep transparent ground so frosted backdrop remains visible end to end.
  assert.match(
    floatingCss,
    /\.floating-side-ask-body \.side-ask,\s*\.floating-side-ask \.side-ask-turns,\s*\.floating-side-ask \.side-ask-footer\s*\{\s*background:\s*transparent;\s*\}/s,
  )
  assert.match(
    floatingCss,
    /@media\s*\(prefers-reduced-transparency:\s*reduce\)\s*\{\s*\.floating-side-ask\s*\{[^}]*background:\s*var\(--panel\);[^}]*-webkit-backdrop-filter:\s*none;[^}]*backdrop-filter:\s*none;/s,
  )
})

test('floating side-ask removes resize-hover and active-resize border highlight lines', () => {
  assert.doesNotMatch(floatingCss, /--side-ask-resize-line/)
  assert.doesNotMatch(floatingCss, /\.floating-side-ask:hover\b/)
  assert.doesNotMatch(floatingCss, /\.floating-side-ask\.is-resizing\b/)
  assert.doesNotMatch(floatingCss, /:has\(\.floating-side-ask-resize:hover\)/)
  assert.doesNotMatch(floatingCss, /@supports\s+not\s+selector\(:has\(\*\)\)/)
  assert.match(e2eSpec, /expect\(await panel\.evaluate\(\(el\) => getComputedStyle\(el\)\.borderTopWidth\)\)\.toBe\('0px'\)/)
  assert.match(e2eSpec, /expect\(await panel\.evaluate\(\(el\) => getComputedStyle\(el\)\.boxShadow\)\)\.toBe\(idleShadow\)/)
})

test('liquid glass refraction layer stays behind content and does not animate the backdrop filter', () => {
  assert.doesNotMatch(windowTsx, /className="floating-side-ask-motion"/)
  assert.match(floatingCss, /\.floating-side-ask::before\s*\{[^}]*position:\s*absolute;[^}]*pointer-events:\s*none;[^}]*border-radius:\s*inherit;/s)
  assert.match(floatingCss, /\.floating-side-ask::before\s*\{[^}]*background:[\s\S]*?linear-gradient\(135deg,\s*var\(--side-ask-glass-sheen\)[\s\S]*?radial-gradient\(120%\s+80%\s+at\s+50%\s+-20%,\s*var\(--side-ask-glass-halo\)/s)
  assert.match(floatingCss, /\.floating-side-ask-body\s*\{[^}]*position:\s*relative;[^}]*z-index:\s*1;/s)
  assert.doesNotMatch(floatingCss, /@keyframes[^{]*\{[^}]*backdrop-filter:/s)
  assert.doesNotMatch(floatingCss, /\.floating-side-ask:hover\b/)
})

test('titlebar controls stay above resize handles and dark glass softens its highlights', () => {
  assert.doesNotMatch(floatingCss, /\.floating-side-ask-titlebar\s*\{[^}]*z-index\s*:/s)
  assert.match(floatingCss, /\.floating-side-ask-back\s*\{[^}]*z-index:\s*3;/s)
  assert.match(floatingCss, /\.floating-side-ask-titlebar\s*>\s*\.icon-button\s*\{[^}]*z-index:\s*3;/s)
  assert.match(floatingCss, /\.floating-side-ask-resize\s*\{[^}]*z-index:\s*2;/s)
  assert.match(floatingCss, /@media\s*\(prefers-color-scheme:\s*dark\)\s*\{\s*\.floating-side-ask\s*\{[^}]*--side-ask-glass-edge:\s*rgba\(255,\s*255,\s*255,\s*0\.14\);[^}]*--side-ask-glass-glint:\s*rgba\(var\(--text-rgb\),\s*0\.07\);[^}]*--side-ask-glass-sheen:\s*rgba\(255,\s*255,\s*255,\s*0\.08\);[^}]*--side-ask-glass-sheen-soft:\s*rgba\(255,\s*255,\s*255,\s*0\.035\);[^}]*--side-ask-glass-halo:\s*rgba\(255,\s*255,\s*255,\s*0\.07\);/s)
})

test('side-ask CSS aligns spacing to the 4px grid with zero negative margins and clean glass surfaces', () => {
  assert.match(floatingCss, /--side-ask-corner-hit:\s*16px;/)
  assert.match(floatingCss, /\.floating-side-ask-titlebar\s*\{[^}]*gap:\s*8px;[^}]*padding:\s*0\s+8px\s+0\s+12px;[^}]*background:\s*color-mix\(in\s+srgb,\s*var\(--window-chrome\)\s+48%,\s*transparent\);/s)
  assert.doesNotMatch(floatingCss, /\.floating-side-ask-titlebar\s*\{[^}]*border-bottom:/s)
  assert.match(floatingCss, /\.floating-side-ask-back\s*\{[^}]*border-radius:\s*8px;/s)

  assert.match(sideCss, /\.side-ask-context-chip\s*\{[^}]*padding:\s*4px\s+8px;/s)
  assert.match(sideCss, /\.side-ask-quote\s*\{[^}]*padding:\s*4px\s+8px\s+4px\s+12px;[^}]*background:\s*var\(--field\);/s)
  assert.doesNotMatch(sideCss, /border-left:\s*3px/)
  assert.match(sideCss, /\.side-ask-turns\s*\{[^}]*gap:\s*12px;/s)
  assert.match(sideCss, /\.side-ask-bubble\s*\{[^}]*padding:\s*8px\s+12px;/s)
  assert.match(sideCss, /\.side-ask-bubble\.asking\s*\{[^}]*gap:\s*8px;/s)
  assert.match(sideCss, /\.side-ask-clear\s*\{[^}]*padding:\s*0\s+12px;/s)
  assert.match(
    sideCss,
    /\.side-ask-composer\s*\{[^}]*padding:\s*8px\s+8px\s+8px\s+12px;[^}]*background:\s*color-mix\(in\s+srgb,\s*var\(--composer-fill\)\s+88%,\s*transparent\);[^}]*box-shadow:\s*var\(--shadow-s\);[^}]*outline:\s*1px\s+solid\s+var\(--outline\);/s,
  )

  for (const css of [floatingCss, sideCss]) {
    assert.doesNotMatch(css, /\b(?:margin|padding|gap|border-radius|corner-hit)[^;]*\b(?:3|5|6|7|10|14)px\b/)
    assert.doesNotMatch(css, /\bmargin-right:\s*1px\b/)
    assert.doesNotMatch(css, /\bmargin(?:-(?:top|right|bottom|left))?\s*:[^;]*-\d/)
  }
})

test('FloatingSideAskWindow translates main conversation back control labels', () => {
  assert.match(windowTsx, /aria-label=\{tr\('Back to main conversation'\)\}/)
  assert.match(windowTsx, /title=\{tr\('Back to main conversation'\)\}/)
  assert.match(windowTsx, /<span className="floating-side-ask-back-text">\{tr\('Main conversation'\)\}<\/span>/)
})
