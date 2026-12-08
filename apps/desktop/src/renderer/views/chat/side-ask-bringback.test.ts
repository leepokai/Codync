import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const panel = readFileSync(new URL('./SideAskPanel.tsx', import.meta.url), 'utf8')
const windowSource = readFileSync(new URL('./FloatingSideAskWindow.tsx', import.meta.url), 'utf8')
const chat = readFileSync(new URL('./ChatView.tsx', import.meta.url), 'utf8')
const composer = readFileSync(new URL('./Composer.tsx', import.meta.url), 'utf8')
const rows = readFileSync(new URL('./ChatRows.tsx', import.meta.url), 'utf8')
const e2e = readFileSync(new URL('../../../../e2e/side-ask.spec.ts', import.meta.url), 'utf8')

test('side ask has no bottom bring-back control; the main-chat back button owns that action', () => {
  assert.doesNotMatch(panel, /Bring conclusion to chat|onBringBack|kind="secondary"/)
  assert.match(windowSource, /className="floating-side-ask-back"[\s\S]*?onClick=\{onBack\}/)
  assert.match(windowSource, /<IconButton title=\{tr\('Close side question'\)\} icon="xmark" size=\{24\} onClick=\{onClose\} \/>/)
  assert.match(chat, /<FloatingSideAskWindow[^>]*onClose=\{closeSideAsk\}[^>]*onBack=\{bringSideAskBack\}/)
  assert.match(e2e, /getByRole\('button', \{ name: 'Bring conclusion to chat' \}\)\)\.toHaveCount\(0\)/)
})

test('side ask has no manual bottom clear control while keeping quote clear and auto-clear', () => {
  assert.doesNotMatch(panel, /side-ask-clear|side-ask-actions|\bonClear\b/)
  assert.match(panel, /onClearQuote\?: \(\) => void/)
  assert.match(panel, /<IconButton title=\{tr\('Clear'\)\} icon="xmark" size=\{20\} onClick=\{\(\) => onClearQuote\?\.\(\)\} \/>/)
  assert.doesNotMatch(chat, /onClear=\{sideAsk\.clear\}/)
  assert.match(e2e, /getByRole\('button', \{ name: 'Clear', exact: true \}\)\)\.toHaveCount\(0\)/)
})

test('back attaches the raw conclusion as an explicit side-ask reply quote', () => {
  assert.match(chat, /function conclusionQuote\(conclusion: string\): ReplyQuote/)
  assert.match(chat, /id: `side-ask:\$\{crypto\.randomUUID\(\)\}`/)
  assert.match(chat, /author: 'side-ask'/)
  assert.match(chat, /text: conclusion/)
  assert.match(chat, /sideAsk: true/)
  assert.doesNotMatch(chat, /Side question conclusion: \{text\}|draftWithConclusion/)
  assert.match(composer, /<QuoteRow quote=\{reply\} className="composer-reply-quote" \/>/)
  assert.match(composer, /title="Cancel reply" icon="xmark" size=\{24\} onClick={cancelReply}/)
})

test('only a side-question quote sends alone, carrying replyTo and clearing the quote bar', () => {
  assert.match(composer, /const sideReply = !!reply && isSideAskQuote\(reply\)/)
  assert.match(composer, /const empty = !draft\.trim\(\) && !files\.length && !sideReply/)
  assert.match(composer, /const bare = !draft && !files\.length && !sideReply/)
  assert.match(composer, /const canSend = !empty && !starting/)
  assert.match(composer, /if \(!onSideAsk\) \{\s*setDraft\(`\/\$\{command\.name\} `\)\s*break\s*\}/)
  assert.match(composer, /const side = !thread && onSideAsk \? sideQuestionOf\(draft\) : null/)
  assert.match(composer, /if \(onSideAsk\(side \|\| undefined, quote\) !== false\)/)
  assert.match(composer, /replyTo: reply \?\? \(about && artifactQuote\(about\)\)/)
  assert.match(composer, /const sent = \(\) => \{\s*cancelReply\?\.\(\)/)
})

test('historical side conclusions are labelled locally and cannot jump to a missing message', () => {
  assert.match(rows, /isSideAskQuote\(quote\) \? `\$\{tr\('Side question'\)\}: `/)
  assert.match(rows, /<QuoteRow quote=\{entry\.data\.replyTo\} jumps=\{!isSideAskQuote\(entry\.data\.replyTo\)\} \/>/)
})

test('closing side ask and switching quotes clear stale side conversation history', () => {
  assert.match(chat, /const closeSideAsk = useCallback\(\(\) => \{\s*sideAsk\.clear\(\)/)
  assert.match(chat, /if \(!floatingSideAsk \|\| !sameSideQuote\(sideQuote, quote\)\) sideAsk\.clear\(\)/)
})

const LANGUAGES = ['de', 'es', 'fr', 'it', 'ja', 'ko', 'pt-BR', 'ru', 'zh-Hans', 'zh-Hant']

test('all ten language catalogs stay aligned, without the removed quote-prefix key', () => {
  const keysets = LANGUAGES.map((language) => {
    const catalog = JSON.parse(readFileSync(new URL(`../../../../../ios/Kit/Sources/CodyncKit/Resources/Languages/${language}.json`, import.meta.url), 'utf8')) as Record<string, string>
    assert.ok(!('Side question conclusion: {text}' in catalog), `${language} still has the old prefix`)
    assert.ok(!('Side question needs a tool-free endpoint. Start Magpie or set CODYNC_SIDE_FALLBACK_URL.' in catalog), `${language} still mentions Magpie`)
    assert.ok(catalog['Side question']?.trim(), `${language} is missing the side question label`)
    assert.ok(catalog['Side question needs Claude Code or CODYNC_SIDE_FALLBACK_URL.']?.trim(), `${language} is missing the fallback hint`)
    assert.ok(catalog['The side question timed out. Try again.']?.trim(), `${language} is missing the timeout error label`)
    assert.ok(catalog['Could not reach the side question endpoint. Check that it is running and try again.']?.trim(), `${language} is missing the unreachable error label`)
    assert.ok(catalog['The side question endpoint returned an error ({detail}).']?.trim(), `${language} is missing the HTTP error label`)
    assert.equal(Object.keys(catalog).length, new Set(Object.keys(catalog)).size, `${language} has duplicate keys`)
    assert.ok(Object.values(catalog).every((value) => typeof value === 'string' && value.trim()), `${language} has empty values`)
    return Object.keys(catalog).sort().join('\n')
  })
  assert.equal(new Set(keysets).size, 1, 'all ten catalogs have the same keys')
})
