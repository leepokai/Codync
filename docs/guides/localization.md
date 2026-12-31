---
description: Read before you add or change a text people see (in any client, or what the host says to them), or a language.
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
- [What the computer says](#what-the-computer-says)
- [Dates, times and numbers](#dates-times-and-numbers)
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
- **A line of keys** in the terminal goes through `keys`; a sheet's foot (`view/foot.rs`) is given the English line and does
  it. A key stands for itself and what it does is a phrase of its own, the apps' button label where there is one, so
  `esc close` needs only `Close`. Write a key in lower case (`esc`, `tab`, `^k`, `j/k`), one wording for one act, and how to
  close the page last.
- The terminal writes a day with `date` and `weekday` (`host/src/tui/view/time.rs`), which know each language's order and names.
- **What a system reads from the app's package by itself** follows the phone's or the computer's language, not the one chosen
  in the app. Each build writes it from the catalogs, so a new text of these is a phrase and nothing else is added:
  - Android, the names in the widget picker and Quick Settings: `translateStrings` in `apps/android/app/build.gradle.kts`
    writes `apps/android/app/src/main/res/values/strings.xml` again for every other language. Never add a `values-<language>`
    folder.
  - iPhone, why it asks for a permission (`INFOPLIST_KEY_…UsageDescription` in `apps/project.yml`), Shortcuts, the phrases
    Siri hears and a widget's settings (App Intents): `tools/apple-package-texts.py` writes them into the app, its widgets and
    its share sheet. Never add a `.strings` file or a string catalog. With those languages in the package, iOS's own
    controls (Copy, Cancel, a date picker) and errors follow the phone's language too.
  - Desktop, why macOS asks for a permission (`extendInfo` in `apps/desktop/electron-builder.yml`), what the Windows installer
    asks (a `LangString` of `apps/desktop/resources/installer.nsh`) and the line under Codync in a Linux menu:
    `apps/desktop/tools/package-texts.cjs` writes them as the app is packaged, and stops when one isn't a phrase.
  - The Mac's screen helper, on the badge it shows while someone watches (`L10n.tr` in `apps/screen-macos`):
    `tools/apple-package-texts.py` too, since the helper doesn't know what was chosen in the app.

## What the computer says

The host never translates: it writes English, and each client looks a text up as it shows it. So what the host says to a
person is a phrase of the catalogs too, and so is what the screen helper it starts (`apps/screen-macos`, `apps/screen-linux`),
Codync Cloud (`cloud/`) and a private relay answer, written so that it is found:

- **Filled in**: `format!("Couldn't start {name}.")` is found by `Couldn't start {name}.`, so a phrase has words of its own
  around each place, and two places never touch. What fills a place [the app owns](#filling-in) is looked up the same way,
  two deep: a reason in its sentence, a setup hint in that reason.
- **Line by line**: each of the first 40 lines of a text is looked up by itself, so a line is a phrase (`Name: {name}`, then
  `Model: {model}`), never every combination of them. A phrase of several lines (`Instructions:\n{text}`) takes all that is
  left as it is: a bot's or a person's words come last, under one.
- **Item by item**: a list in a place the app owns, when every item is a phrase and `, ` or `; ` parts them
  (`Updated {bot}: Name, Model`).
- **Whose words**: a bot's or a person's are shown as they wrote them and never given to the translator, for a message “The user
  wants to use pnpm” fits `{name} wants to use {other}`. So the host says which words are its own. An alert's `ours` names
  its title, its body or both (`Words::Ours` in `host/src/remote/push.rs`). A choice card with `ours` has the host's
  choices, and its question up to the first blank line; a message in the user's place with `ours`, its text.
  An approval card of the host's own is labeled by `Kind::tool` (`host/src/actions/exec.rs`), and every client then
  translates its title and details.
- **An error a person can meet is a sentence**, with a capital letter, its period and what to do. One that only whoever works
  on the code meets starts in lower case, has no period and stays English. `.context("…")` on a failure is shown as
  `context: cause`: a person's sentence goes in `map_err`.

## Dates, times and numbers

Left to itself the system writes a date in the phone's or the computer's language, which can be another one than the app's.
So each client has one home for what the system writes, in the app's language with the device's own region and clock:
`AppFormat` on the iPhone (`CodyncKit/AppFormat.swift`) and Android (`design/AppFormat.kt`), `appFormat` on the desktop
(`shared/app-format.ts`), `view::time` in the terminal, which always counts 24
hours. A view asks it for a time, a date, an age, a length, a number or a
size; what needs another form asks the system with a `locale` that comes from there. On Android a time comes only from
`AppFormat`, since `java.time` doesn't know the phone's clock. Unit symbols (KB, %, the terminal's
`3m05s`) are the same in every language.

## What is checked

- **The catalogs**, by the desktop's unit test `apps/desktop/src/renderer/lib/catalogs.test.ts`: every one has the same keys,
  none twice, with every placeholder kept; every [What's new](../features/whats-new.md) title, body and note is a phrase;
  a translation keeps no English words; a Russian, Japanese, Korean or Chinese one in Latin letters alone was left in English
  (or put in the wrong file), so it is translated, or listed in the test as a name; and one that quotes a control
  (`“Reach from anywhere”`) calls it what the app shows on it in that language.
- **The texts**, by one rule in two places: `interface-text` in `tools/repo-lint.mjs` for the iPhone, Android, the terminal,
  the host, its screen helpers and the cloud (`tools/interface-text.mjs`, on every commit and in CI) and the ESLint rule
  `interface/text` for the desktop (`apps/desktop/tools/interface-text.mjs`, which asks TypeScript what a name stands for).
  Their tests stand beside them (`tools/interface-text-test.mjs`, `apps/desktop/tools/interface-text.test.mjs`). The rule
  fails on
  1. a text that reaches the screen, a screen reader, a notification, a shortcut or a system menu without the translator;
     it is followed through constants, functions, parameters, lists, states and the raw values of a Swift `enum`, so the
     finding stands on the line that writes it and names the one that shows it;
  2. a text given to the translator that no catalog has, looked up whole, with what fills it in (`tr("Default" + " ✓")`);
  3. a sentence that is in no catalog, wherever it is written, except in a call to a logger; in the terminal, any text of
     words, with a period or not, each act of a line of keys, and such a line given to `tr` instead of `keys`; in the host,
     also an error that starts with a capital letter, what its own alerts, notices and failed steps say, and a line of its own
     below someone's words;
  4. what went wrong or what the computer says shown without the translator, told by its name: `error`, `failure`, `reason`,
     `warning`, `gaps` (or `…Error`, `loadFailure`), `…Issue`, `…Unavailable`, `activity`, `setup`, `installHint`. Filled into
     a sentence, it is looked up with it: `tr(fill('Not held on {computer}: {reason}', …))`, not `fill(tr(…), …)`;
  5. the computer's own word for something, read off what it sent and shown as it is: `status`, `state`, `kind`, `phase`,
     `role` (`run.status` is `approval`; its phrase is `Needs you`);
  6. in an app's package, a label, a permission's reason, a text of an App Intent or of the Windows installer that isn't a phrase.
- **What the system writes**: `app-format` in `tools/repo-lint.mjs` fails on a call for a date, a time, a number or a size
  that names no `locale` on its line. One whose text is read, or the same in every language, says so with
  `// app-format-ok: <reason>` on its line or the line above.
- **Texts outside the apps' own screens**, by a test each: `PackageTextTest` reads what Android takes from the package on phones set to
  other languages (an instrumented test, so [CI's Android e2e](test-stack/phones-in-ci.md) runs it), and `RoundWidgetWordsTests` draws the
  iPhone's round Lock Screen widget in every language and fails when a word leaves its circle.

A text that must stay as it is (each language's own name in the language menu, sample data, what only an agent reads) says
why: `// interface-text-ok: <reason>` on its line or the line above on the phones, in the terminal and in the host, where one
above a function, a list, a `match` arm or a statement holds for all in it, and
`// eslint-disable-next-line interface/text -- <reason>` on the desktop. Names of products and agents, addresses, paths and
commands need none; a new product's name is added to `NAMES` in `tools/phrases.mjs`. A host file whose every text is for
agents, or printed by a terminal command, is on the `except` list in `tools/interface-text.mjs`. What an approval card
asks (`Ask { title, detail }`) is checked there too: a person reads it.

It can't see a word without a period that goes through a callback or an object without a type, and a value whose name says it
holds someone's name; nor in the host what `.context(…)` adds, and a piece that goes into another text without a word of its
own around it. So look at a new screen once in another language too: the iPhone takes it as a launch argument
(`-appLanguage zh-Hant`), a debug build of the Android app as the launch intent's extra `appLanguage`, the desktop in
Settings, the terminal from its palette (`^k`, *App language…*).

## Limits

- **What the computer says** is in English where it isn't Codync's: what an agent, a command or a server answered, and what a
  failed update of the host tells. So is an error only whoever works on the code meets, a schedule no phrase fits, and the page a
  browser shows after a sign-in.
- **A package has only one of some texts**: the deb's description and the picture in the Mac's disk image stay in English.
- **The iPhone's round Lock Screen widget** gives a long word a second line or smaller letters (`RoundWidgetCount`), since iOS cuts the
  widget to a circle. It hasn't been looked at on a real Lock Screen.
- **Six messages call the [Extensions](../features/marketplace.md) page by another word than its title**: `Open {name} in Extensions to sign in.`
  and `Set up Composio in Extensions first.` in Traditional Chinese and Korean, and in Korean also the two empty lists of a bot's
  settings (`No connectors yet. …`, `No skills yet. …`). The catalog test doesn't see it: it compares only a name the English phrase quotes.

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
