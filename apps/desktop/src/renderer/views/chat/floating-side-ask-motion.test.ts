import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import {
  initialSideAskMotionState,
  nextSideAskMotionState,
  shouldFinishSideAskExit,
  SIDE_ASK_ENTER_MS,
  SIDE_ASK_EXIT_MS,
  SIDE_ASK_SHELL_EXIT_ANIMATION,
} from './floating-side-ask-motion.ts'

const source = readFileSync(new URL('./FloatingSideAskWindow.tsx', import.meta.url), 'utf8')
const css = readFileSync(new URL('./floating-side-ask.css', import.meta.url), 'utf8')

test('opening a side ask enters with a damped lift and leaves drag geometry on the positioned shell', () => {
  assert.equal(initialSideAskMotionState(false), 'closed')
  assert.equal(nextSideAskMotionState(true, 'closed', false), 'open')
  assert.equal(SIDE_ASK_ENTER_MS, 220)
  assert.match(source, /data-state=\{motionState\}/)
  assert.doesNotMatch(source, /floating-side-ask-motion">/)
  assert.match(source, /ref=\{shell\}/)
  assert.match(css, /\.floating-side-ask\[data-state='open'\]\s*\{[^}]*animation:\s*side-ask-shell-in\s+var\(--side-ask-enter\)\s+both;/s)
  assert.match(css, /@keyframes side-ask-shell-in[\s\S]*translateY\(14px\)\s+scale\(\.965\)[\s\S]*transform:\s*none/)
  assert.match(css, /--side-ask-enter:\s*220ms\s+cubic-bezier\(0\.22,\s*1,\s*0\.36,\s*1\)/)
})

test('closing waits for the exit animation or its timeout before unmounting, and ignores child animations', () => {
  assert.equal(nextSideAskMotionState(false, 'open', false), 'closing')
  assert.equal(SIDE_ASK_EXIT_MS, 160)
  assert.equal(
    shouldFinishSideAskExit('closing', false, true, SIDE_ASK_SHELL_EXIT_ANIMATION),
    true,
  )
  assert.equal(shouldFinishSideAskExit('closing', false, false, SIDE_ASK_SHELL_EXIT_ANIMATION), false)
  assert.equal(shouldFinishSideAskExit('closing', false, true, 'side-ask-window-out'), false)
  assert.equal(shouldFinishSideAskExit('open', false, true, SIDE_ASK_SHELL_EXIT_ANIMATION), false)
  assert.match(source, /onAnimationEnd=\{onShellAnimationEnd\}/)
  assert.match(source, /setTimeout\(\(\) => \{[\s\S]*setMotionState\('closed'\)[\s\S]*\}, SIDE_ASK_EXIT_MS\)/)
  assert.match(source, /inert=\{motionState === 'closing' \? true : undefined\}/)
  assert.match(css, /\.floating-side-ask\[data-state='closing'\]\s*\{[^}]*pointer-events:\s*none;[^}]*animation:\s*side-ask-shell-out\s+var\(--side-ask-exit\)\s+both;/s)
  assert.match(css, /@keyframes side-ask-shell-out[\s\S]*transform:\s*none;[\s\S]*translateY\(10px\)\s+scale\(\.975\)/)
})

test('reopening during exit cancels the pending unmount and restores the open state', () => {
  let state = initialSideAskMotionState(false)
  state = nextSideAskMotionState(true, state, false)
  state = nextSideAskMotionState(false, state, false)
  assert.equal(state, 'closing')
  state = nextSideAskMotionState(true, state, false)
  assert.equal(state, 'open')
  assert.match(source, /if \(exitTimer\.current !== null\) \{[\s\S]*clearTimeout\(exitTimer\.current\)/)
  assert.match(source, /if \(motionState !== 'closing' \|\| open\) return/)
  assert.match(source, /querySelector<HTMLInputElement>\('\.side-ask-input'\)\?\.focus\(\)/)
  assert.match(source, /if \(open && motionState === 'open'\) focusInput\(\)/)
})

test('reduced motion closes immediately and keeps Stage 1D back and escape paths intact', () => {
  assert.equal(nextSideAskMotionState(false, 'open', true), 'closed')
  assert.match(source, /prefersReducedSideAskMotion\(\)/)
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)[\s\S]*animation:\s*none;[\s\S]*transform:\s*none;/)
  assert.doesNotMatch(css, /floating-side-ask-motion/)
  assert.match(source, /closesSideAskOnKey\(event\.key, event\.isComposing\)/)
  assert.match(source, /className="floating-side-ask-back"[\s\S]*onClick=\{onBack\}/)
  assert.match(source, /IconButton[^>]*icon="xmark"[^>]*onClick=\{onClose\}/)
})
