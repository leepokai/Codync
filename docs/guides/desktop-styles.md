# Desktop styles

Electron and the website demo compile Tailwind CSS 4 locally with `@tailwindcss/vite`. The renderer's `styles/theme.css` imports the theme and utilities, scans TS and TSX, and keeps the app reset in the base layer. Preflight would also reset the editor and embedded terminal.

Use complete `tw:` tokens, including in conditional branches. The prefix keeps the utilities distinct from hooks used for hit testing, drag targets and Playwright. Put shared utilities in `styles/shared.ts` or with their component. The spacing unit is 4px. Use semantic colors such as `tw:bg-surface`, `tw:text-secondary` and `tw:data-highlighted:bg-field`.

The neutral surfaces, readable column, unfilled replies, rounded message box and ink buttons draw from [ChatGPT](https://chatgpt.com/) and [Apps SDK UI](https://github.com/openai/apps-sdk-ui). Keep Codync's avatars, status colors, platform fonts and SF Symbols.

## Tokens (`styles/theme.css`)

- **Color**: `--text`, `--secondary`, `--tertiary`, `--danger`, `--attention` (status text), `--accent`, surfaces (`--background`, `--surface`, `--panel`, `--bubble-*`, `--chat-*`, `--chrome-fill`, `--composer-fill`), strokes (`--border`, `--chrome-stroke`, `--stroke-strong`, `--outline` for the 1px edge of floating layers: the composer, sheets, dialogs and menus), fills with their ink (`--accent-fill`/`--on-accent`, `--danger-fill`/`--on-danger`, `--warning`/`--on-warning`), the failed notification dot's coral (`--dot-failed`, never `--danger`), `--added`/`--removed`, `--code-background`, `--scrim`, the chosen option of a segmented choice or chip (`--chip-on`, `--chip-shadow`). Sheets and dialogs sit on `--sheet` (a step above the page in dark mode) with grouped rows on `--group` and text fields on `--field`, tints that stack; inside `.modal-content` the page tokens point at them (`--background` → `--sheet`, `--surface` and `--bubble-agent` → `--group`, `--bubble-user` → `--field`), so a view styled with the page tokens fits a sheet unchanged. Every color has a light and a dark value. Views use the tokens, or `rgba(var(--text-rgb), a)` for a tint of the text color; a literal only where the color must not follow the theme (white behind a QR code or a favicon).
- **Type ramp**: `--text-large-title` 26, `--text-title` 20, `--text-title2` 18, `--text-title3` 16, `--text-body` 14, `--text-callout` 13, `--text-caption` 12 (points, scaled by the text size preference). `lib/fonts.ts` maps the macOS style names onto it (`headline` and `body` → body, `compactBody` → callout, `subheadline`, `footnote`, `caption`, `caption2`, `compactSecondary` → caption).
- **Radius**: `--radius-xs` 8, `--radius-s` 10, `--radius-m` 12, `--radius-l` 16, `--radius-xl` 20, `--radius-pill`. **Shadow**: `--shadow-s` (resting), `--shadow-m` (floating chrome), `--shadow-l` (menus, panels), `--shadow-xl` (sheets, dialogs).
- **Motion**: `--hover`, `--fade`, `--press`, `--morph`, `--send` (the reader's own message going in), `--layout`, `--ease`, `--ease-out`, `--spring`. The island has its own (`--island-spring`, `--island-fold`) in `views/island/island.css`.

## Primitives (`components/`)

| Need | Use |
| --- | --- |
| Text in a type style and color | `<Text size="caption" tone="secondary" weight="semibold" mono as="div">` (`Text.tsx`). With `size` the weight defaults to regular (bold for `headline`); without it, size and weight come from around it. `truncate` ends one line with an ellipsis and is never wider than its box (so it truncates in a column that doesn't stretch it), `lines={n}` clamps to n lines, `grow` takes a stack's free space, `tabular` lines digits up |
| A row / a column | `<HStack gap={8}>` (centered vertically; `align="stretch"` or `"baseline"` otherwise) / `<VStack gap={8}>` (`Stack.tsx`); `grow` takes the free space, `shrink` lets it shrink so text inside can truncate; `justify`, `wrap`, `as` |
| Space between stack items | `<Spacer />`, `<Spacer min={8} />` |
| A fixed-width column that centers an icon, so labels line up | `<IconSlot width={18} tone="secondary">` |
| A row's title with a note under it | `RowLabel` (`Controls.tsx`) |
| Reorder by dragging | `pointerDrag` (`lib/pointer-drag.ts`), not native drag and drop: the pointer holds a closed hand, and a roster row lifts as a smaller, translucent copy that settles into its slot |
| A sheet's content | `<SheetPage>` with a `ModalHeader` (`Overlay.tsx`); `ModalHeader` takes an `icon` (an SF Symbol name on a tile, or a logo element), a title that wraps to two lines, a `subtitle` (up to two lines, the rest in its tooltip), and `onClose` when it heads a panel instead of a modal. A `Sheet` without `height` fits its content up to `maxHeight` (and the window); `FormSheet` does that unless `fixed` (content that fills the card or slides in pages that do: a terminal, an agent sheet) |
| One line with an ellipsis on an element that isn't `Text` | `.truncate` |
| Content that blurs and fades out where it scrolls under chrome or past a scroll view's edge | One treatment in `controls.css`: `.scroll-edges` on a scroll container (both edges, shown only while there is more past them; every page scroller carries the class), or a `.scroll-edge.top` / `.bottom` element a view places over its chrome (it sets the box and `--edge-solid`, how far from the chrome's side the fill stays whole: the sidebar header, the chat's top, the composer). `--edge-fill` is the fill it sits on, over the page's `--background` (`.card-section-rows` sets it); `--edge-size` (`theme.css`) is a scroll view's fade length |
| Plain action or toggle | `Action`, `ToggleAction` and `ToolRow` from `Primitives.tsx`. Prefer `Button` and `IconButton` for standard actions. `CardAction` uses a non-native Base UI button root for a single keyboard stop that contains pointer controls. |
| Text, multiline, form, fieldset | `TextInput`, `TextArea`, `EntryForm`, `FieldGroup`. Use explicit submit buttons. File and time fields keep the native input type. |
| Filtered options | `FilterList`, `FilterInput`, `Results` and `Result` for an inline Base UI combobox. The composer keeps its own slash and mention lists because these complete a token at the caret inside a contenteditable document. |
| Tabs, choices, audio seeking and hints | `TabStrip`, `Tab`, `Options`, `Option`, `SeekBar` and `Tip` in `Choices.tsx`. The draggable splitter, spinner and drawn rings retain their app-specific geometry. |
| Controls | `Controls.tsx`, `Overlay.tsx`, `Menu.tsx`, `Icon.tsx`; `Hairline`, `Pill`, `Switch` and `ProgressBar` take a `className` for a view's own sizing, a menu beside an anchor is an `AnchoredMenu` (rows from `items`) and a panel of its own an `AnchoredPanel` (`children`), both in `Menu.tsx` |

## Where a style goes

1. Text styling is `Text` props; layout is `HStack`/`VStack`/`Spacer`.
2. Put fixed styles in Tailwind utilities. Reserve CSS for tokens and resets, platform drag regions, masks, keyframes, complex container and sibling selectors, and terminal geometry. Never build a parallel set of rules with `@apply`.
3. No static inline styles. Inline `style` only for values computed at runtime: a size or color from props or data, a measured width, a transform that follows state. Keep the static part of that element in its class.
4. A pattern repeated across views becomes a primitive or a shared class here; don't copy it.
5. Anything clickable shows the pointing hand (a `:where` rule in `theme.css`, so a view's own `cursor` wins); text fields show the text cursor.
6. A component built on Base UI styles its states from Base UI's data attributes, not classes of its own: `[data-starting-style]` / `[data-ending-style]` for the open and close transitions (Base UI keeps the element mounted until they end), `[data-highlighted]`, `[data-checked]`, `[data-active]`, `[data-disabled]`; a positioned panel sizes itself with `--available-height` and grows from `--transform-origin`.
