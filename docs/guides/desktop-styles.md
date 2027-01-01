---
description: Read before you style anything in the desktop renderer, or when the lint refuses an inline `style`.
---

# Desktop styles

How the desktop renderer (`apps/desktop/src/renderer/`) styles its views. Views hold no styling of their own: text, layout and visuals come from the shared primitives and tokens below, and an inline `style` is left only for values computed at runtime. What each token is for is in the
[visual language](../design/visual-language.md); [the lint](#the-lint) holds the stylesheets and the views to them.

## Tokens (`styles/theme.css`)

- **Color**: `--text`, `--secondary`, `--tertiary`, `--danger`, `--attention` (status text), `--accent`, surfaces (`--background`, `--surface`, `--panel`, `--bubble-*`, `--chat-*`, `--chrome-fill`, `--composer-fill`), strokes (`--border`, `--chrome-stroke`, `--stroke-strong`, `--outline` for the 1px edge of floating layers: the composer, sheets, dialogs and menus), tints of the ink (`--field`, `--field-strong`, `--focus` around a text field in use, `--selection`), grounds that say something (`--danger-tint`, `--find-match`), fills with their ink (`--accent-fill`/`--on-accent`, `--danger-fill`/`--on-danger`, `--warning`/`--on-warning`), the failed notification dot's coral (`--dot-failed`, never `--danger`), `--added`/`--removed`, `--code-background`, `--scrim`, the chosen option of a segmented choice or chip (`--chip-on`, `--chip-shadow`). Sheets and dialogs sit on `--sheet` (a step above the page in dark mode) with grouped rows on `--group` and text fields on `--field`, tints that stack; inside `.modal-content` the page tokens point at them (`--background` → `--sheet`, `--surface` and `--bubble-agent` → `--group`, `--bubble-user` → `--field`), so a view styled with the page tokens fits a sheet unchanged. Every color has a light and a dark value; one that must not follow the theme is `--white`, `--black` or `--shade` (the dark disc or tag over a picture). What lies on a black stage (a computer's screen) sits in `.on-black`, which turns the ink white there. A color the design needs and lacks becomes a token here first. Colors that are data, not styling, live with it: the bots' in `lib/theme.ts`, the agents' in `components/agent-brands.ts`.
- **Spacing**: `--space-2` … `--space-40`, a token for each step of the [scale](../design/visual-language.md#spacing); a stack's `gap` and a `Spacer`'s `min` take the step's number (`gap={8}`, the type `Space` in `lib/design-values.ts`). A negative one is `calc(-1 * var(--space-8))`.
- **Type ramp**: `--text-display` 48 (a code compared between two devices), `--text-large-title` 26, `--text-title` 20, `--text-title2` 18, `--text-title3` 16, `--text-body` 14, `--text-callout` 13, `--text-caption` 12 (at the default text size, scaled by `--scale`). `lib/fonts.ts` maps the macOS style names onto it (`headline` and `body` → body, `compactBody` → callout, `subheadline`, `footnote`, `caption`, `caption2`, `compactSecondary` → caption).
- **Text size**: the preference (11 to 18, default 12: `DEFAULT_TEXT_SIZE` in `lib/prefs.ts`) is the size of messages and the composer (`--conversation`), and size / 12 scales the ramp (`--scale`) and Markdown headings and code (`--md-heading-*`, `--md-code`, by `--md-scale`), with no floor. Those sizes are drawn for 12, so changing the default means redrawing them. A token follows the text size by itself: never multiply one by `--scale`. Only what stands on something of a fixed size stays as it is: a number on a badge (`--badge-text`), a symbol on a tile (`scaled={false}`; an `Icon` grows with the text otherwise).
- **Radius**: `--radius-xs` 6, `--radius-s` 10, `--radius-m` 12, `--radius-l` 16, `--radius-xl` 22, `--radius-pill`, the same as the phones'; a logo's or an icon's tile takes `tileRadius(size)` (`lib/design-values.ts`), a circle `50%`. **Shadow**: `--shadow-s` (resting), `--shadow-m` (floating chrome), `--shadow-l` (menus, panels), `--shadow-xl` (sheets, dialogs).
- **Motion**: `--hover`, `--fade`, `--press`, `--morph`, `--send` (the reader's own message going in), `--layout`, `--ease`, `--ease-out`, `--spring`. The island has its own (`--island-spring`, `--island-fold`) in `views/island/island.css`.

## Primitives (`components/`)

| Need | Use |
| --- | --- |
| Plain action or toggle | `Action`, `ToggleAction` and `ToolRow` from `Primitives.tsx`. Prefer `Button` and `IconButton` for standard actions. `CardAction` uses a non-native Base UI button root for a single keyboard stop that contains pointer controls. |
| Text, multiline, form, fieldset | `TextInput`, `TextArea`, `EntryForm`, `FieldGroup`. Use explicit submit buttons. File and time fields keep the native input type. |
| Filtered options | `FilterList`, `FilterInput`, `Results` and `Result` for an inline Base UI combobox; `PaletteList` in place of `FilterList` where nothing is selected, so Enter opens the first row from the start. The composer keeps its own slash and mention lists because these complete a token at the caret inside a contenteditable document. |
| Tabs, choices, audio seeking and hints | `TabStrip`, `Tab`, `Options`, `Option`, `SeekBar` and `Tip` in `Choices.tsx`. The arrow keys, Home and End pick in a `TabStrip` and in `TabChoice` (`Controls.tsx`); in a `SegmentedChoice` they only move the focus and Enter or Space picks, so use it for a value that is saved. A view in a `TabStrip` that focuses itself when it mounts checks `arrowsOnTab()` (`lib/arrows-on-tab.ts`) first. The draggable splitter, spinner and drawn rings retain their app-specific geometry. |
| Text in a type style and color | `<Text size="caption" tone="secondary" weight="semibold" mono as="div">` (`Text.tsx`). With `size` the weight defaults to regular (bold for `headline`); without it, size and weight come from around it. It wraps; `truncate` ends one line with an ellipsis and `lines={n}` clamps to n lines ([text that fits](#text-that-fits)). `grow` takes a stack's free space, `tabular` lines digits up |
| A row / a column | `<HStack gap={8}>` (a step of the spacing scale; centered vertically; `align="stretch"` or `"baseline"` otherwise) / `<VStack gap={8}>` (`Stack.tsx`); `grow` takes the free space (`grow="words"` in a stack that wraps: at least a few words of it); `justify`, `wrap`, `as` |
| Space between stack items | `<Spacer />`, `<Spacer min={8} />` |
| A fixed-width column that centers an icon, so labels line up | `<IconSlot width={18} tone="secondary">` |
| A row's title with a note under it | `RowLabel` (`Controls.tsx`); a long note wraps, inside a path too |
| A label with its value on the right | `ValueRow` (`Controls.tsx`): plain text in `value`, which wraps (`truncate`: one line with an ellipsis); a control in `children`, alone or after the text. What has no room beside the label stands under it |
| Reorder by dragging | `pointerDrag` (`lib/pointer-drag.ts`), not native drag and drop: the pointer holds a closed hand, and a roster row lifts as a smaller, translucent copy that settles into its slot |
| A sheet's content | `<SheetPage>` with a `ModalHeader` (`Overlay.tsx`); `ModalHeader` takes an `icon` (an SF Symbol name on a tile, or a logo element), a title that wraps to two lines, a `subtitle` (up to two lines), and `onClose` when it heads a panel instead of a modal. A `Sheet` without `height` fits its content up to `maxHeight` (and the window), or up to `growsTo` where more may come while it is open: then its top stays where it opened and nothing on it moves; `FormSheet` does that unless `fixed` (content that fills the card or slides in pages that do: a terminal, an agent sheet). What stands under the header of such a sheet goes in a `SheetBody`, a column that scrolls where the window is too low for all of it |
| One line with an ellipsis on an element that isn't `Text` | `.truncate` |
| A title beside buttons, as in the window's bar | `.title-pill`, with `<Text truncate>` for the name and `truncate="first"` for what follows it (a dev server, who started a thread) |
| A page whose content scrolls under a header or a message box | `PageFrame`, `ListFrame` or `ScrollPage` (`PageFrame.tsx`): [pages](#pages) |
| Controls | `Controls.tsx`, `Overlay.tsx`, `Menu.tsx`, `Icon.tsx`; `Hairline`, `Pill`, `Switch` and `ProgressBar` take a `className` for a view's own sizing, a menu beside an anchor is an `AnchoredMenu` (rows from `items`) and a panel of its own an `AnchoredPanel` (`children`), both in `Menu.tsx` |

## Pages

What scrolls blurs and fades out where it meets chrome, on every page. There is one way to build such a page, `components/PageFrame.tsx`, which places the edges itself:

| Page | Use |
| --- | --- |
| The header and the message box float over the content, which scrolls under both: the chat, a conversation in the side panel, a thread, a new thread, an artifact | `<PageFrame header={…} composer={…} over={…}>` with the content as `children`. The content leaves `--composer-height` (the frame measures it) under its end. Content that can't read that height (an artifact's own page) is told it by `onComposerHeight`; it then shows whole around the box, with no edge under it, and takes the clicks beside it. `over` covers the whole page (a call, an artifact) |
| A list under its own header, in the window's sidebar | `<ListFrame header={…}>` around the `.roster` |
| The content scrolls beside its header: a sheet's title, the panel's tabs, a settings page, a search field over its matches | `<ScrollPage className="…">` as the scroller; `gap` and `align` stack its children. `CardForm` and `Results` are one already |

- The look is one treatment in `controls.css` (`.scroll-edge`, and `.scroll-edges` for a scroller's own two, shown only while there is more past them); `page-frame.css` sets where each edge sits. ESLint (`codync/renderer-controls`) rejects those classes outside `PageFrame.tsx`.
- `--edge-fill` is the fill the content sits on, over the page's `--background` (`.card-section-rows` sets it); `--edge-size` (`theme.css`) is a scroller's fade length; `--header-solid` is how far down a `PageFrame`'s edge stays whole, for a header that is bare text. A scroller that stacks its rows with a gap, or has padding under them, says so in `--edge-gap` and `--edge-end`.
- A menu has no header and keeps its plain scroller. `e2e/page-frame.spec.ts` checks the edge on each kind of page, light and dark ([Reduce transparency](test-stack/flaky.md#flaky-the-machine)).

## Text that fits

A text never leaves its box, whatever name, language or text size comes ([which text does what](../design/visual-language/text-that-fits.md)). `Text` wraps by itself; one line that ends in "…" is one of:

| Prop of `Text` (class) | For | Gives way |
| --- | --- | --- |
| `truncate` (`.truncate`) | A name, a path, a preview | Before buttons, icons and words that wrap |
| `truncate="first"` (`.truncate-first`) | What follows a name | Before the name, and it goes whole where no word has room |
| `truncate="whole"` (`.truncate-whole`) | The app's own word beside names, in a bar or a chip | After the names, and it shows whole or not at all |

- **A stack around texts needs nothing to let them shrink**: a cut text counts as little as a letter in every stack around it, and the one that holds it gives way before its neighbours. A button wraps its label when it has a line to itself, and is never cut.
- **Words beside controls**: `<HStack wrap>` with `grow="words"` on the words (a `Text` or a stack) puts the controls on the next line rather than leave the words less than 12em. `ValueRow` does it by itself.
- **The app's own words are never cut.** A component that takes both kinds (`Option`, `MarketRow`, a composer menu's row) has a prop `own` for them: the words then wrap.
- **A cut line has no padding above or below**: the next line would show in it. Put the padding on an element around it.
- **The whole is read by pointing at it**: `lib/cut-text.ts` listens for the whole window and shows a cut text, a field's hint or its content in a tooltip. A `title` only says what isn't on screen.

## Where a style goes

1. Text styling is `Text` props; layout is `HStack`/`VStack`/`Spacer`.
2. Anything else static (padding, background, radius, size, position, borders) is a class in the view's CSS file, named after the view (`.bot-row`, `.notification-dot`), written with the tokens above.
3. No static inline styles. Inline `style` only for values computed at runtime: a size or color from props or data, a measured width, a transform that follows state. Keep the static part of that element in its class.
4. A pattern repeated across views becomes a primitive or a shared class here; don't copy it.
5. Anything clickable shows the pointing hand (a `:where` rule in `theme.css`, so a view's own `cursor` wins); text fields show the text cursor.
6. A component built on Base UI styles its states from Base UI's data attributes, not classes of its own: `[data-starting-style]` / `[data-ending-style]` for the open and close transitions (Base UI keeps the element mounted until they end), `[data-highlighted]`, `[data-checked]`, `[data-active]`, `[data-disabled]`; a positioned panel sizes itself with `--available-height` and grows from `--transform-origin`.

## The lint

`npm run lint` holds the values to the tokens (rules and exemptions: [what is checked](../design/visual-language.md#what-is-checked)). Stylelint reads the stylesheets (`tools/design-values-css.mjs`) and ESLint the views (`tools/design-values-tsx.mjs`); both take the tokens from `theme.css`, and each finding names the one to use. A second pair of rules (`codync/text-fit` and `layout/text-fit`, from `tools/text-fit.mjs`) refuses what keeps a text on one line or cuts it by hand (`nowrap`, `text-overflow`, a line clamp): [text that fits](#text-that-fits).

- `npm run lint:css -- --fix` writes every number that a token holds as that token (`8px` → `var(--space-8)`). A number between two steps is yours to decide: the finding names both.
- After a merge conflict, or on a branch from before the tokens: keep your version of the line and run that command.
- A length that is measured, not chosen, is a custom property named for what it measures (`--header-solid`, `--queued-tuck`), so the reason is in its name.
- What a rule can't know is excused where it stands, with its reason: `/* stylelint-disable codync/design-values -- <why> */` … `/* stylelint-enable codync/design-values */` around the declaration (inside a value on several lines a comment has no effect), `// eslint-disable-next-line design/values -- <why>` in a view, and the same with the text rules' names. One without a reason fails, and so does one that no longer silences anything. The island's stylesheets are exempt as a whole (`stylelint.config.mjs`): it is drawn over the screen, black in both themes and sized to the camera housing it grows from.
