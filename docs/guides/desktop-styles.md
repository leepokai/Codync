# Desktop styles

How the desktop renderer (`apps/desktop/src/renderer/`) styles its views. Views hold no styling of their own: text, layout and visuals come from the shared primitives and tokens below, and an inline `style` is left only for values computed at runtime.

## Tokens (`styles/theme.css`)

- **Color**: `--text`, `--secondary`, `--tertiary`, `--danger`, `--attention` (status text), `--accent`, surfaces (`--background`, `--surface`, `--panel`, `--bubble-*`, `--chat-*`, `--chrome-fill`, `--composer-fill`), strokes (`--border`, `--chrome-stroke`, `--stroke-strong`, `--outline` for the 1px edge of floating layers: the composer, sheets, dialogs and menus), fills with their ink (`--accent-fill`/`--on-accent`, `--danger-fill`/`--on-danger`, `--warning`/`--on-warning`), the failed notification dot's coral (`--dot-failed`, never `--danger`), `--added`/`--removed`, `--code-background`, `--scrim`, the chosen option of a segmented choice or chip (`--chip-on`, `--chip-shadow`). Sheets and dialogs sit on `--sheet` (a step above the page in dark mode) with grouped rows on `--group` and text fields on `--field`, tints that stack; inside `.modal-content` the page tokens point at them (`--background` → `--sheet`, `--surface` and `--bubble-agent` → `--group`, `--bubble-user` → `--field`), so a view styled with the page tokens fits a sheet unchanged. Every color has a light and a dark value. Views use the tokens, or `rgba(var(--text-rgb), a)` for a tint of the text color; a literal only where the color must not follow the theme (white behind a QR code or a favicon).
- **Type ramp**: `--text-large-title` 26, `--text-title` 20, `--text-title2` 18, `--text-title3` 16, `--text-body` 14, `--text-callout` 13, `--text-caption` 12 (at the default text size, scaled by `--scale`). `lib/fonts.ts` maps the macOS style names onto it (`headline` and `body` → body, `compactBody` → callout, `subheadline`, `footnote`, `caption`, `caption2`, `compactSecondary` → caption).
- **Text size**: the preference (11 to 18, default 12: `DEFAULT_TEXT_SIZE` in `lib/prefs.ts`) is the size of messages and the composer (`--conversation`), and size / 12 scales the ramp (`--scale`) and Markdown headings and code (`--md-scale`), with no floor. Those sizes are drawn for 12, so changing the default means redrawing them.
- **Radius**: `--radius-xs` 7.5, `--radius-s` 10, `--radius-m` 12.5, `--radius-l` 15, `--radius-xl` 20, `--radius-pill`. **Shadow**: `--shadow-s` (resting), `--shadow-m` (floating chrome), `--shadow-l` (menus, panels), `--shadow-xl` (sheets, dialogs).
- **Motion**: `--hover`, `--fade`, `--press`, `--morph`, `--send` (the reader's own message going in), `--layout`, `--ease`, `--ease-out`, `--spring`. The island has its own (`--island-spring`, `--island-fold`) in `views/island/island.css`.

## Primitives (`components/`)

| Need | Use |
| --- | --- |
| Plain action or toggle | `Action`, `ToggleAction` and `ToolRow` from `Primitives.tsx`. Prefer `Button` and `IconButton` for standard actions. `CardAction` uses a non-native Base UI button root for a single keyboard stop that contains pointer controls. |
| Text, multiline, form, fieldset | `TextInput`, `TextArea`, `EntryForm`, `FieldGroup`. Use explicit submit buttons. File and time fields keep the native input type. |
| Filtered options | `FilterList`, `FilterInput`, `Results` and `Result` for an inline Base UI combobox; `PaletteList` in place of `FilterList` where nothing is selected, so Enter opens the first row from the start. The composer keeps its own slash and mention lists because these complete a token at the caret inside a contenteditable document. |
| Tabs, choices, audio seeking and hints | `TabStrip`, `Tab`, `Options`, `Option`, `SeekBar` and `Tip` in `Choices.tsx`. The arrow keys, Home and End pick in a `TabStrip` and in `TabChoice` (`Controls.tsx`); in a `SegmentedChoice` they only move the focus and Enter or Space picks, so use it for a value that is saved. A view in a `TabStrip` that focuses itself when it mounts checks `arrowsOnTab()` (`lib/arrows-on-tab.ts`) first. The draggable splitter, spinner and drawn rings retain their app-specific geometry. |
| Text in a type style and color | `<Text size="caption" tone="secondary" weight="semibold" mono as="div">` (`Text.tsx`). With `size` the weight defaults to regular (bold for `headline`); without it, size and weight come from around it. `truncate` ends one line with an ellipsis and is never wider than its box (so it truncates in a column that doesn't stretch it), `lines={n}` clamps to n lines, `grow` takes a stack's free space, `tabular` lines digits up |
| A row / a column | `<HStack gap={8}>` (centered vertically; `align="stretch"` or `"baseline"` otherwise) / `<VStack gap={8}>` (`Stack.tsx`); `grow` takes the free space, `shrink` lets it shrink so text inside can truncate; `justify`, `wrap`, `as` |
| Space between stack items | `<Spacer />`, `<Spacer min={8} />` |
| A fixed-width column that centers an icon, so labels line up | `<IconSlot width={18} tone="secondary">` |
| A row's title with a note under it | `RowLabel` (`Controls.tsx`); a long note wraps, inside a path too |
| A label with its value on the right | `ValueRow` (`Controls.tsx`): plain text in `value`, which wraps beside the label (`truncate`: one line with an ellipsis, the rest in its tooltip); a control in `children`, alone or after the text, which doesn't shrink: never put long text there |
| Reorder by dragging | `pointerDrag` (`lib/pointer-drag.ts`), not native drag and drop: the pointer holds a closed hand, and a roster row lifts as a smaller, translucent copy that settles into its slot |
| A sheet's content | `<SheetPage>` with a `ModalHeader` (`Overlay.tsx`); `ModalHeader` takes an `icon` (an SF Symbol name on a tile, or a logo element), a title that wraps to two lines, a `subtitle` (up to two lines, the rest in its tooltip), and `onClose` when it heads a panel instead of a modal. A `Sheet` without `height` fits its content up to `maxHeight` (and the window); `FormSheet` does that unless `fixed` (content that fills the card or slides in pages that do: a terminal, an agent sheet) |
| One line with an ellipsis on an element that isn't `Text` | `.truncate` |
| A page whose content scrolls under a header or a message box | `PageFrame`, `ListFrame` or `ScrollPage` (`PageFrame.tsx`): [pages](#pages) |
| Controls | `Controls.tsx`, `Overlay.tsx`, `Menu.tsx`, `Icon.tsx`; `Hairline`, `Pill`, `Switch` and `ProgressBar` take a `className` for a view's own sizing, a menu beside an anchor is an `AnchoredMenu` (rows from `items`) and a panel of its own an `AnchoredPanel` (`children`), both in `Menu.tsx` |

## Pages

What scrolls blurs and fades out where it meets chrome, on every page. There is one way to build such a page, `components/PageFrame.tsx`, which places the edges itself:

| Page | Use |
| --- | --- |
| The header and the message box float over the content, which scrolls under both: the chat, a conversation in the side panel, a thread, a new thread, an artifact | `<PageFrame header={…} composer={…} over={…}>` with the content as `children`. The content leaves `--composer-height` (the frame measures it) under its end. `composerBelow` gives the box a row of its own under content that can't leave that room (an artifact's own page); `over` covers the whole page (a call, an artifact) |
| A list under its own header, in the window's sidebar | `<ListFrame header={…}>` around the `.roster` |
| The content scrolls beside its header: a sheet's title, the panel's tabs, a settings page, a search field over its matches | `<ScrollPage className="…">` as the scroller; `gap` and `align` stack its children. `CardForm` and `Results` are one already |

- The look is one treatment in `controls.css` (`.scroll-edge`, and `.scroll-edges` for a scroller's own two, shown only while there is more past them); `page-frame.css` sets where each edge sits. ESLint (`codync/renderer-controls`) rejects those classes outside `PageFrame.tsx`.
- `--edge-fill` is the fill the content sits on, over the page's `--background` (`.card-section-rows` sets it); `--edge-size` (`theme.css`) is a scroller's fade length; `--header-solid` is how far down a `PageFrame`'s edge stays whole, for a header that is bare text. A scroller that stacks its rows with a gap, or has padding under them, says so in `--edge-gap` and `--edge-end`.
- A menu has no header and keeps its plain scroller. `e2e/page-frame.spec.ts` checks the edge on each kind of page, light and dark.

## Where a style goes

1. Text styling is `Text` props; layout is `HStack`/`VStack`/`Spacer`.
2. Anything else static (padding, background, radius, size, position, borders) is a class in the view's CSS file, named after the view (`.bot-row`, `.notification-dot`), written with the tokens above.
3. No static inline styles. Inline `style` only for values computed at runtime: a size or color from props or data, a measured width, a transform that follows state. Keep the static part of that element in its class.
4. A pattern repeated across views becomes a primitive or a shared class here; don't copy it.
5. Anything clickable shows the pointing hand (a `:where` rule in `theme.css`, so a view's own `cursor` wins); text fields show the text cursor.
6. A component built on Base UI styles its states from Base UI's data attributes, not classes of its own: `[data-starting-style]` / `[data-ending-style]` for the open and close transitions (Base UI keeps the element mounted until they end), `[data-highlighted]`, `[data-checked]`, `[data-active]`, `[data-disabled]`; a positioned panel sizes itself with `--available-height` and grows from `--transform-origin`.
