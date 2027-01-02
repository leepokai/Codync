# Visual language

How every Codync screen looks, on every client: quiet, black and white, the content first and the chrome out of the
way, in the manner of the ChatGPT desktop and iPhone apps (references in [`reference/`](reference/)). The tokens live in
`apps/desktop/src/renderer/styles/theme.css`, and on the phones in `Palette` (colors) and `DesignValues` (spacing,
corners) of CodyncKit's `Design/` (iPhone) and of the Android `design` module; this page says how to use them. Placement
rules (which control, which menu) are in [UI conventions](ui-conventions.md).

## Five rules

1. **One ink, three strengths.** Text is `text`, `secondary` or `tertiary`; nothing else carries meaning by color.
2. **Fill steps, not lines.** A surface is set off by a fill a step from what is behind it: the page, the bubble
   (`bubble-agent`), then tints of the ink over it: `group`, `field`, and `field-strong` for what is pressed or chosen.
   Fill **or** border, never both; only floating layers (sheets, dialogs, menus, the message box) get the 1px `outline`. A
   dashed outline marks a card that isn't counted like its neighbours: a bot's threads outside the limit, in a card of
   their own under **Threads** a small gap below its seats, each row with an info button
   ([work](../features/work.md#in-the-apps)), and what is there only until it happens, its follow-ups under **Later**
   ([follow-ups](../features/follow-ups.md)).
3. **Three levels of type per block.** A card or row uses at most a headline, the body and a caption.
4. **One radius scale, one spacing scale.** No value outside the tokens below; a lint checks it on every client
   ([what is checked](#what-is-checked)).
5. **Every element has a job.** If its job can't be said in one sentence, or the same fact is already shown elsewhere
   on screen, it goes ([no unexplained elements](#review)).

## Color

| Use | Token |
|---|---|
| What is read: titles, answers, messages | `text` |
| Supporting words: a request quoted, a hint, an inactive control | `secondary` |
| Metadata: where, when, counts | `tertiary` |
| The one thing that must be done next | `accent-fill` (black / white), at most one per screen, never inside a card |
| A well, a text field; a hovered row or button, the chosen row of a list | `field` |
| Pressed; a chosen control; hovered where the ground is a `field` already | `field-strong` |
| Needs you | `warning` / `attention` (amber): the status mark only, never a fill or a whole line. The words Find matched are the one amber ground (`find-match`) |
| Error, destructive | `danger` (red): error text only. `danger-fill` is the ground of a destructive confirm button and, on the phones, of what ends a call or a turn at once: one red in both themes, on which white words read. `danger-tint` lies behind an error in the conversation, nowhere else |
| What must not follow the theme | `white`, `black`, `shade`: paper under a QR code or a web page, a knob, a screen and what lies on a picture |
| Glass over a page with colors of its own | `glass`: [glass over a page](visual-language/glass-over-a-page.md) |
| Glass on a phone that saves battery or draws slowly | nearly solid, by itself: [light glass](visual-language/light-glass.md) |
| Identity | the bot's own color, on its avatar only; an agent's brand colors, on its logo only ([agent logos](#agent-logos)) |

No green or blue in UI chrome (diff `added`/`removed` and a pull request's state glyph, `--pr-*`, excepted), no gradients (an agent's own logo excepted; the lens under a finger on [the phones' tabs](ui-conventions/phone-tab-lens.md) also has an edge and color at its rim), no status dots beside every row, no
tinted backgrounds for emphasis. Both themes are designed, not inverted: each token has its dark value in the same file.

The desktop palette is a quiet neutral set (`styles/theme.css`): light ground `#ffffff`, list column `#f6f6f6`, ink
`#1a1c1f`; dark ground `#181818`, list column `#141414`, ink `#dfdfdf`, menus `#2d2d2d`, sheets `#363636`. `secondary`
and `tertiary` are the ink at about 70% and 50%; hairlines are the ink at 8% (`border`) and 12–16% (`stroke-strong`,
the line around a text field); `field` is the ink at 5% (dark 8%) and `field-strong` at 11% (dark 15%). The primary
button is an ink pill (`accent-fill`) with the ground's color as its text.

The phones' palette (`Palette` in iOS `Theme.swift` and Android `Palette.kt`, the same tokens and values in both) is
starker: light ground `#ffffff`, `surface` `#f4f4f4`, ink `#141414`; dark ground `#0a0a0a`, `surface` `#141414`, ink
`#f2f2f2`. The user's bubble is `#e2e2e2` / `#363636`, an agent's bubble and cards `#f0f0f0` / `#1c1c1c`; `field` is the
ink at 6 % and `fieldStrong` at 12 %. Android's widgets can't read `Palette` and have the same values in `WidgetPalette`;
the website's live phone draws the light ones. `tools/phone-palette-test.mjs` checks that every token agrees between all
four, and that the ground, ink and bubbles are these.

A bot's reply in a chat or a thread sits in a bubble on the desktop and the phones, never straight on the page, whatever
its words hold (code, a table, a long message folded); a shared file or an artifact is a card of its own. On the phones
the bubble is `bubbleAgent`, radius 18, 16 pt at the sides and 10 above and below (`AgentBubble` in `ChatRows.swift` /
`ChatRows.kt`), and the website's live phone draws it so. The terminal UI draws no bubbles.

Known limit on the phones: a code block's fill (`codeBackground`, `#f4f4f4` / `#111111`) is close to the bubble it lies
in, about 1.04:1 light and 1.11:1 dark, so the block's edge barely shows; its text (about 17:1 in both) reads clearly.

## Type

The ramp is the platform's (macOS / iOS text styles; desktop `--text-*`, scaled by the user's text size; on the desktop body 14, callout and menus 13, caption 12, section titles 16–18, page titles 20, body weight 430). A size is always a step of it, never a number:

| Role | Style | Weight |
|---|---|---|
| A code compared between two devices | `display` (48) | semibold, monospace |
| Page title | `title` / `largeTitle` | semibold |
| A card's question, a section's heading | `headline` | semibold |
| Messages, answers, row titles | `body` | regular; medium only for the chosen or first answer |
| Secondary line under a row, quoted request | `subheadline` / `callout` | regular |
| Metadata, hints, timestamps | `caption` | regular, `tertiary` |
| Where nothing larger fits: a widget's notes, a badge, a tab's title | `mini` (10; desktop `--badge-text`) | regular; a title medium |

A phone's widgets, Live Activities and the bar over a chat have a size of their own, so their words are the same styles
at the default text size, whatever size the reader has set (iPhone `.fixedTextSize()`, Android `FixedTextSize`).

- **A text never leaves its box**: it wraps, or ends in "…" ([which does what](visual-language/text-that-fits.md)).
- Weight and ink do the hierarchy; size steps stay small. Never bold body text for emphasis inside UI.
- **Monospace only for literal machine text** (a command, a path, a tool name, a key), in `secondary`; when it is a
  quote of what is asked, it sits in a well (`field`, `radius-s`, 8 × 10 padding).
- Sentence case everywhere; no uppercase labels with tracking, no trailing periods on labels.
- Digits that line up (counts, times, numbered answers) are tabular.

## Spacing

Every padding, margin and gap is a step of one scale. A step is named by its value (desktop `--space-8` and
`gap={8}`, the phones `Space.s8`) and has a job that repeats on every client:

| Step | Its job |
|---|---|
| 2 | A title and the note under it, a mark in its pill |
| 4 | What reads as one thing: a symbol and its word in a chip, the parts of a line |
| 6 | A small icon and its label, the sides of a small pill, the rim of a menu |
| 8 | Controls in a row, an icon and its text, a row's top and bottom |
| 10 | An avatar or a logo and its name, a heading and its card, a bubble's or a field's top and bottom |
| 12 | Groups in a card (the question, the answers), a row's sides |
| 14 | A desktop card's padding, the sides of a button or a field |
| 16 | A phone card's padding, a bubble's sides, one card and the next in a list |
| 20 | The sides of a sheet, a dialog and a phone's page |
| 24 | One section and the next, on a desktop page or in a phone's sheet |
| 32 | One section and the next on a phone's page, the sides of a desktop page |
| 40 | The free side of a bubble or a card in the chat, the room above an empty page |

- A number between two steps goes to the one whose job it does. A step joins the scale only for a job that repeats on
  every client and that no neighbour does.
- A card's rows run 8 wider than its text, so their badges line up under it.
- Between cards in a conversation: the transcript's own gap; never extra margins on a card.
- Pages take the whole width beside the rail. A scrolling page or panel blurs and fades what scrolls past its top or
  bottom edge into the ground, only while there is more that way. Every edge (under a header, the panel's tabs, the
  composer, a list's end) is one treatment: the ground whole over the chrome, then eased out along a smoothstep over
  about 48 pt past it, never a linear ramp or a short fade, which read as a hard band (desktop: `.scroll-edge` /
  `.scroll-edges` in `components/controls.css`, placed by the shared page frame,
  [pages](../guides/desktop-styles.md#pages); Android: `ScrollEdge` in the
  `design` module; iOS: the system's soft scroll edge). Over an artifact's page the
  phones put more of the ground there: [the header](visual-language/glass-over-a-page.md#the-header).

## Shape

One scale of corners, the same on every client (the phones' `Radius.s`):

| Token | Radius | Used for |
|---|---|---|
| `radius-xs` | 6 | Badges, keys, the command capsule |
| `radius-s` | 10 | Rows, wells, tabs, a field inside a card |
| `radius-m` | 12 | A field on the page, a bordered list box, a list's selected row |
| `radius-l` | 16 | A card that asks nothing: a settled one, a file, a notice; on the desktop bubbles, sheets, dialogs and menu rows |
| `radius-xl` | 22 | Cards that ask, the message box; on the desktop menus |
| `radius-pill` | half its height | Chips and buttons, a phone's message box at rest |

- The phones' chat bubble is 18, a corner of its own (`Radius.bubble`). An icon's or a logo's tile has 28 % of its size,
  as an app icon has (desktop `tileRadius`, the phones' `Radius.tile`).
- A shape nested in another uses the smaller step: the outer corner less the padding between them (a menu's 22 and its
  rim of 6 give its rows 16).
- Shadows only on what floats (`shadow-s` … `shadow-xl`); nothing in the page casts one.

## What is checked

On the desktop, the iPhone and Android a padding, margin or gap, a corner radius, a type size and a color outside the
tokens above fail the lint, whose message names the token to use: Stylelint and ESLint on the desktop ([the
lint](../guides/desktop-styles.md#the-lint)), `tools/phone-design-values.mjs` for the phones, which `tools/repo-lint.mjs`
runs on every pull request ([lint rules](../guides/clean-code/lint-rules.md)). Each has a `--fix` that writes a number a
token holds as that token. This page and every client's tokens are compared too: a step that is in one and not in
another fails.

Not on a scale, so not checked: a width or height, an offset (`top`, `left`), safe areas, a 1px line, a length that is
measured (the height of the header above, the width of the icon beside; it has a name that says what it measures), and
what is drawn rather than laid out: icons, rings, the orb, the island and the workflow canvas. Nor is what belongs to the
system: Android draws its menus, sheets and dialogs after the iPhone's, with iOS's own colors and corners, all in the
`design` module's `SystemLook.kt`. Any other exception stands alone with its reason (`// design-value-ok: <reason>` on a
phone, a disable comment with ` -- reason` on the desktop).

## The card

Every card the agent puts in a conversation (a choice, an approval, a sign-in, a file to review) has one anatomy, so
two cards next to each other read as one family:

1. **Question**: `headline`, what is asked, in words a person uses.
2. **Context line**: `caption` `tertiary`, where and from what (a computer, a folder, a background task); its one
   action (**Show more**) sits at the end of this line, `caption` medium `secondary` with a chevron.
3. **Quoted material**, when there is any: the request, the command, the option's preview, in a well ([an approval's](../features/chat-messages/approval-cards.md) is never cut).
4. **Answers**: one row per answer, 36 px tall, a 22 px badge (`field` fill, its number or key in `secondary`
   semibold) and the label in `body` `text`; the row fills with `field` on hover or press. No filled buttons, no red,
   the first answer the safe one. The terminal draws the same rows with its own keys.
5. **Settled**: the card folds to one line, `radius-l`: the question's subject and how it ended, in `secondary`. An
   approval's has no fill ([its line](../features/chat-messages/answered-requests.md)).

A card that asks (a choice, an approval, another computer's request) is as wide as the chat leaves the agent's side, up
to 560 at the default text size and growing with the text, so a question of a few sentences reads whole where there is
room ([how much of it shows](../features/chat-messages.md#choice-cards)): `.permission-card` on the desktop, `askingCard`
on the iPhone and Android, where only a tablet or an open foldable reaches that width. The terminal draws these cards
across the whole chat. A sign-in's card stays a small form, up to 400.

## Controls

- [Icons first](icon-first.md) for clear actions and states. Keep accessible names, tooltips, choices that need words and the **Try again** link.
- Hover is a fill (`field`) and so are press and a chosen control (`field-strong`), never an outline or a color shift;
  disabled is 40 % opacity.
- Every tap that shows or hides something animates with `Motion` (`layout` for size, `fade` for appearance); nothing
  moves on its own (no pulses, shimmers or loops beyond a spinner while waiting).
- Every loading state is `Spinner`, which draws the app's own thinking orb (working, `secondary` ink), never a
  system spinner or a turning arc: `Controls.tsx` on the desktop, CodyncKit `Design/Spinner.swift`, the `design`
  module's `Spinner` on Android. A working mark (a task, thread or workflow run that is going) is the same orb, never a
  plain or pulsing dot; a task's needs-you mark (the Work capsule, the bot's Threads panel, a thread's header) is the orb
  listening in amber (`warning`). The thread lists' notification dots stay dots ([notification dots](notification-dots.md)). Lint checks it on the desktop
  (system and hand-made indicators), the iPhone (system indicators and a turning `repeatForever`) and Android (system
  indicators); a hand-made Compose animation, the terminal and the site go unchecked
  ([lint rules](../guides/clean-code/lint-rules.md)). The terminal can't draw the orb and keeps its braille spinner. One exception: the
  iPhone's native `List` screens (bot list, Usage, Manage computers, the model panel) keep the system `.refreshable`
  control, which can't take a custom view; the chat's own pull-to-refresh shows `Spinner`.

## The conversation capsule

Center each 28-point pill in the transcript, even in a run. Its `field` fill has no border. Each pill represents one
round ([contents](../features/conversations.md#capsule)). Words in `footnote`, `secondary`; the other side's name
semibold in `text`, and after it what the round is about in `text`. Waiting is a word and the thinking orb, waiting on the user words in `attention` and the amber orb, failed in `danger` with a warning mark.
Held below Allow, the level is there too, a symbol and a word in `secondary`: `checkmark.shield` Auto, `hand.raised` Ask.
Allow is the normal level, so a view that only shows the level leaves it out; one where it is chosen lists it. The capsule
normally fits on one line. At large text sizes the status can wrap. Cut the topic first, then the name, never how it
stands, the level or the chevron. The chevron is `chevron.right`; `chevron.down`, which flips, where what came of it
opens in place. Folded rounds share a centered line, `footnote` in `secondary`, whose `chevron.right`
turns down as they open under it. In the conversation's header the same capsule is larger. It is
not the [command capsule](#slash-commands), which is smaller and stands in text.

## The conclusion card

What a side handed on ([contents](../features/conversations/records.md#where-it-shows)): a
block as wide as the column, `field` fill, no line, `radius-l` with 14 of padding on the desktop and 16 on the phones.

- **Title**: `checkmark.circle` at 16 in `text`, 8 of space, and **Conclusion** in `headline`.
- **Under it**, 2 down, a `footnote` line in `secondary` that wraps: **→** and whose chat or thread it went to, then, below
  Allow, the level's symbol and word.
- **The words**, 10 down, as a message's: same size, same Markdown. A long one folds like a message, with
  **Show more** at its foot.

The terminal draws it on the `band` fill, the title bold after `✓`, the rest indented.

## The round divider

Where a [round](../features/conversations.md#rounds) of a page begins: a hairline on each side of its topic (`footnote`
semibold, `text`), its state and, below Allow, its level. A line like that of folded talks opens the
records it began with.

## Slash commands

Every `/` command shows as a **capsule** (a `field` pill: its source's symbol and its name; no line) wherever it
acts: in the `/` list's row icon, in the message box and in a sent bubble, the same symbol in all three and on every
client. The shape is the desktop's `.command-capsule` everywhere: corner radius 6, 6 of side padding, 4 between the
14 symbol and the name, medium weight. A capsule means "this does something here", so it is drawn where the command acts: any command leading the
message, and a skill (Codync's, or the agent's own with `skill`) anywhere. The one exception: a command that only runs
at the start (`/plan`, an agent's `/compact`) written later in the text stays plain text. Rules and behavior:
[commands](../features/marketplace.md#commands).

The symbol says where the command comes from. The host decides an agent command's source (`agentCommands[].source`,
`host/src/agent/bot/commands.rs` `CommandSource`); clients only map it to a symbol (desktop `Icon`, Android `Symbol`),
or, for the agent's own commands and skills, to the logo of the agent the bot runs on now (`runningAgent`, its fallback's
while one answers; the same `AgentIcon` as the roster and the model chip; desktop `CommandIcon.tsx`, iPhone and Android
`CommandIcon`).

| Source | How the host knows | Symbol |
| --- | --- | --- |
| Codync's built-in command | the client's own list | its own: `/plan` `list.bullet.clipboard`, `/side` `questionmark.circle`, `/new` `arrow.counterclockwise`, the terminal's `/servers` `server.rack` |
| Codync skill (Extensions, bot settings) | `bot.skills` | `book.pages` |
| The agent's own command (`/compact`, a bundled skill without a file Codync knows) | `source: "command"` | the agent's logo (Claude Code's, Codex's …; `terminal` for an agent without one) |
| The agent's own skill (`~/.claude/skills`, the project's `.agents/skills` …) | `source: "skill"` | the agent's logo, as its commands |
| A plugin's skill or command (`<plugin>:<name>`) | `source: "plugin"` | `puzzlepiece.extension` |
| An MCP server's prompt (`mcp:<server>:<prompt>`) | `source: "mcp"` | `point.3.connected.trianglepath.dotted` (Extensions' connectors) |

A host older than `source` sends none: a command marked `skill` then counts as `skill`, any other as `command`. The
terminal has no symbols: its capsule is the word in the chip style, and its `/` list names the source in words
(Codync, plugin, MCP, the agent's name for its commands and skills). The phones keep their box the platform's own text
field, so there a capsule draws its symbol where the `/` is and names the command by its `/<name>` word (a Codync
skill's id, not its title; so does a skill later in a sent bubble) ([command capsule](../features/marketplace.md#commands)).

## Tool calls

A tool call in the steps and an approval is one line: a symbol, then a sentence of what it does
(**Add task: Fix login**, **GitHub · Create pull request**), then its state (the orb while it runs, an ink check, a
`danger` cross). A Codync tool's symbol is the one the app already uses for the feature it acts on (Threads'
checklist for a task, the custom Bots, Workflows and codync-network marks …); only a tool whose feature has no
symbol in the app gets an SF Symbol of its own. An outside service's tool shows its logo (`ServiceLogo`), else the
MCP mark. Its arguments open under it as name and value rows in a `field` well. Mapping and rules:
[tool calls](../features/chat-messages.md#tool-calls).

## Agent logos

An agent's logo is always drawn in that agent's official colors, wherever it appears (the model chip and panel, the
roster's badge, threads, fallbacks, agent sheets, `/` commands, usage's "Original icon", widgets, the tray): never in
`secondary` or a caller's color. The marks are the ACP registry's one-color SVGs (`apps/desktop/src/renderer/assets/agents/`,
copied into CodyncKit `ProviderIcons.xcassets`, and converted for Android by `apps/android/tools/agent_icons.py`), painted with the brand's color or
gradient from one table per platform: desktop `components/agent-brands.ts`, CodyncKit `Design/AgentBrand.swift`,
Android `AgentIcon.kt` (values from each brand's own palette, as lobe-icons records them; `tools/repo-lint.mjs` fails when the three disagree). The colors stay the same
in both themes; an agent whose official mark is black (Codex/OpenAI, Cursor, Copilot, OpenCode, Grok, Cline, Goose …)
is drawn in ink, which is that mark's official white version in dark mode. An agent without a logo gets the `terminal`
symbol in ink. A logo that is a picture in its own colors (Doubao's portrait) is drawn as it is: desktop `pictures`
in `AgentIcon.tsx`, an iOS asset rendered as original, Android `agentIconIsColor` (generated from its fills). The
roster's **Agent portrait** setting (Appearance) shows either the bot's icon with the agent's logo as a corner badge
(default) or only the agent's logo as the face (a group: its members' logos). The terminal UI draws no logos.

## Review

Before a UI change is done, for each new or changed element:

- What is its job, in one sentence? Where else is the same fact shown? Remove it if the answer is "nowhere new".
- Does it use only the tokens above (ink, fill steps, type roles, spacing, radius)?
- Is it the card anatomy, a row, or an existing control, rather than a new shape?
- Does it look right in dark mode and at the largest text size?
- Is it the same on the desktop, iPhone, Android and terminal ([cross-platform rule](../../AGENTS.md#cross-platform-ui-changes))?
