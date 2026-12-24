---
description: Read before you add or change a text people see, or a language, in any client.
---

# Interface languages

Each device can choose Follow system, English, Simplified Chinese, Traditional
Chinese, Japanese, Korean, French, German, Spanish, Brazilian Portuguese, Russian or Italian.
Desktop and phone settings hold the choice; the terminal command palette cycles
its own saved preference. Regional variants use their language's catalog.
Portuguese system tags (`pt`, `pt-BR`, `pt_BR.UTF-8`, `pt-PT`) use `pt-BR`, shown
as **Português (Brasil)** after Spanish. Unsupported system languages use English.
The saved `zh` identifier continues to mean Simplified Chinese.

The canonical UTF-8 JSON catalogs live in
`apps/ios/Kit/Sources/CodyncKit/Resources/Languages/`. iOS bundles them, desktop
imports them, the terminal embeds them, and Android includes that directory as
an asset source. Do not create a second Android copy.

English source phrases are the lookup keys. All catalogs must have identical
keys, spell each key once (JSON readers keep only the last one, so the other
translation is lost), and preserve every `{placeholder}`. Missing phrases fall back to English;
Traditional Chinese retains its existing Simplified fallback. Translate an
interface template before inserting a user's name or text. Conversation content
is not translated.

## Contents

- [Writing a text](#writing-a-text)
- [What is checked](#what-is-checked)
- [Limits](#limits)
- [Filling in](#filling-in)
- [The languages](#the-languages)

## Writing a text

Reuse a phrase that says the same before you add one: `git grep -i '<a word of it>' -- '*/Languages/zh-Hant.json'`.
A new one goes in all ten catalogs in the same change. Then give it to the client's translator:

| Client | A phrase | With something filled in |
|---|---|---|
| Android | `tr("New bot")` in a composable; `val tr = translator()` for a callback; `context.translated("New bot")` in a service or a notification | `fill(tr("Connect {name}"), "name" to host)` |
| iPhone | `L10n.tr("New bot")` | `L10n.fill(L10n.tr("Connect {name}"), ["name": host])` |
| Desktop | `const tr = useTr()`, then `tr('New bot')`; `trNow('New bot')` outside React, for it doesn't follow a language switch by itself | `fill(tr('Connect {name}'), { name: host })` |
| Terminal | `tr("New bot")`; `keys("↵ open · esc close")` for a line of keys | `l10n::fill(&tr("Connect {name}"), &[("name", host)])` |

- A component that shows a label translates it itself, unless it may be someone's own words (a bot's name, a title), which
  its caller knows.
- **A sentence for a person ends with its period, one for a log doesn't** (`Couldn't open the file.`, `unexpected frame 12`).
  What an app's own code throws or hands to a callback may be written in English there: whoever shows it translates it,
  so a value that keeps one is called `error`, `failure`, `loadError`, `sendFailure`….
- **A line of keys** in the terminal goes through `keys` (`put_keys`, `keys_in` and `form_footer` draw one): a key stands for
  itself and what it does is a phrase of its own, the apps' button label where there is one, so `esc close` needs only
  `Close`. Write a key in lower case (`esc`, `tab`, `^k`, `j/k`), one wording for one act, and how to close the page last: a
  line too long for its page loses the parts before that.
- The terminal writes a day with `date` and `weekday` (`host/src/tui/view/time.rs`), which know each language's order and names.
- What Android reads from the package by itself (the names in the widget picker and Quick Settings) stands in
  `apps/android/app/src/main/res/values/strings.xml`. The build writes that file for every other language from the catalogs
  (`translateStrings` in `apps/android/app/build.gradle.kts`): never add a `values-<language>` folder. These texts follow
  the phone's language, not the one chosen in the app.

## What is checked

- **The catalogs**, by the desktop's unit test `apps/desktop/src/renderer/lib/catalogs.test.ts`: every one has the same keys,
  none twice, with every placeholder kept; every [What's new](../features/whats-new.md) title, body and note is a phrase;
  a translation keeps no English words; a Russian, Japanese, Korean or Chinese one in Latin letters alone was left in English
  (or put in the wrong file), so it is translated, or listed in the test as a name; and one that quotes a control
  (`“Reach from anywhere”`) calls it what the app shows on it in that language.
- **The apps' texts**, by one rule in two places: `interface-text` in `tools/repo-lint.mjs` for the iPhone, Android and the
  terminal (`tools/interface-text.mjs`, on every commit and in CI) and the ESLint rule `interface/text` for the desktop
  (`apps/desktop/tools/interface-text.mjs`, which asks TypeScript what a name stands for). Their tests stand beside them
  (`tools/interface-text-test.mjs`, `apps/desktop/tools/interface-text.test.mjs`). The rule fails on
  1. a text that reaches the screen, a screen reader, a notification, a shortcut or a system menu without the translator;
     it is followed through constants, functions, parameters, lists, states and the raw values of a Swift `enum`, so the
     finding stands on the line that writes it and names the one that shows it;
  2. a text given to the translator that no catalog has, looked up whole, with what fills it in (`tr("Default" + " ✓")`);
  3. a sentence that is in no catalog, wherever it is written, except in a call to a logger; in the terminal, any text of
     words, with a period or not, each act of a line of keys, and such a line given to `tr` instead of `keys`;
  4. a value named `error` or `failure` (or `…Error`, `…Failure`) shown without the translator;
  5. in Android's package, a label or a string that isn't a phrase.
- **Texts outside the apps' own screens**, by a test each: `PackageTextTest` reads what Android takes from the package on phones set to
  other languages (an instrumented test, so [CI's Android e2e](test-stack/phones-in-ci.md) runs it), and `RoundWidgetWordsTests` draws the
  iPhone's round Lock Screen widget in every language and fails when a word leaves its circle.

A text that must stay as it is (each language's own name in the language menu, sample data) says why: `// interface-text-ok: <reason>` on
its line or the line above on the phones and in the terminal, `// eslint-disable-next-line interface/text -- <reason>` on the desktop. Names of
products and agents, addresses, paths and commands need none; a new product's name is added to `NAMES` in `tools/phrases.mjs`.

It can't see what the computer says (the host writes English, and a client translates it when the catalogs have it), a word
without a period that goes through a callback or an object without a type, and a value whose name says it holds
someone's name. So look at a new screen once in another language too: the iPhone takes it as a launch argument
(`-appLanguage zh-Hant`), a debug build of the Android app as the launch intent's extra `appLanguage`, the desktop in
Settings, the terminal from its palette (`^k`, *App language…*).

## Limits

- **Dates and times** are mostly in the system's language, and on the iPhone in English, the only language of its app bundle
  (`RelativeTime` on both phones, `Intl.DateTimeFormat(undefined, …)` on the desktop). A routine's timeout and a bot's follow-ups are in
  the app's (`appLocale()` on Android, SwiftUI's `locale` on the iPhone, `useIntlLocale()` on the desktop).
- **File sizes on the iPhone** are in English for the same reason (`ByteCountFormatter`). On Android and the desktop `{count} bytes` is a
  phrase, and `KB`, `MB` and `GB` stay as they are.
- **The languages a call can hear** are named in the phone's language on Android (`PlatformSpeech.name`), in the app's on the iPhone
  and the desktop.
- **What iOS and macOS read from the app's bundle** is written there in English only: why the app asks for a permission
  (`INFOPLIST_KEY_NS…UsageDescription` in `apps/project.yml`, `extendInfo` in `apps/desktop/electron-builder.yml`) and, on the iPhone,
  the actions in Shortcuts (`BotShortcuts.swift`) and the options under Edit Widget (`CodyncWidgets.swift`). The catalogs have nearly
  all of the iPhone's phrases, but iOS doesn't look there.
- **What the computer says** (its notices, cards and errors) is in English where the catalogs don't have it.
- **Someone's own words are translated where they are given to the translator** and are a phrase, or fit one with places: a message
  “The user wants to use pnpm” fits `{name} wants to use {other}`. Four known places do that: a quoted message (`ChatRows.swift`) and what
  dreaming added or archived (`MemoryView.swift`) on the iPhone, a workflow step's line on Android, such as the name of a bot called
  Reviewer (`WorkflowDetailView.kt`), and an idle bot's last message in the desktop's tray menu (`tray.ts`).
- **The iPhone's round Lock Screen widget** gives a long word a second line or smaller letters (`RoundWidgetCount`), since iOS cuts the
  widget to a circle. With one bot waiting it still says the plural *Need you*, while the rectangular one uses the singular
  (`AccessoryWidgetCard.swift`). It hasn't been looked at on a real Lock Screen.
- **A choice card on the desktop** (`DecisionCard.tsx`) uses `trNow`, so after a language switch it keeps the old words until the chat
  draws it again.

## Filling in

A captured name, title, query, sign-in code or message is opaque, even when it
matches an English interface phrase. Only app-owned `{hint}`, `{error}`,
`{setup}`, `{kind}`, `{when}`, `{status}`, `{reason}`, `{shortcut}`, `{changes}` and `{tool}` slots
translate recursively. Cloud errors use `{reason}` and `{hint}` for their
interface text; keyboard hints use `{shortcut}`. Substitute captured values in
one pass so a name containing another placeholder's spelling stays literal.
When matching a filled sentence back to its phrase, `{count}`, `{unread}` and
`{cap}` take only numbers and `{version}` only a version (`2.47.0`, `2.47.0-dev`),
so free text such as "You have reached your limit." never fills "You have {version}.".

## The languages

Russian system locales (including `ru-RU` and `ru_RU.UTF-8`) use `ru`, shown
as **Русский** after Brazilian Portuguese. The Russian catalog uses a fixed
glossary (бот, ведущий агент, рутина, коннектор) and count-neutral phrases such
as «Ботов: {count}» so every number remains grammatical.

Italian system locales (including `it-IT` and `it_CH.UTF-8`) use `it`, shown
as **Italiano** after Russian. The catalog began as a machine translation and
every entry was then corrected against a fixed glossary (bot, agente, agente
principale, routine, connettore); no native speaker has reviewed it yet.

The Japanese, Korean, French, German and Spanish catalogs began as machine
translations of public interface copy, with reviewed overrides for common
controls. They have not had a complete native-speaker review. Phrases added
since are translated by agents in the change that adds them, in most languages
without a native speaker reading them. Translation improvements should change the
canonical catalog and run the catalog test, together with the affected client checks.

For a new language, add its catalog and register its identifier/native name in
Swift `AppLanguage`, desktop `appLanguages`, Android `AppLanguage`, and terminal
`AppLanguage`. Add it to the Swift package resources, desktop imports, and Rust
embedded catalogs; Android picks up the shared JSON automatically. One not written
in Latin letters also goes in `SCRIPTS` in `catalogs.test.ts`. Test explicit
selection, persistence, regional system tags, unknown-language fallback, widgets,
and the desktop tray. Update the iPhone release notes.
