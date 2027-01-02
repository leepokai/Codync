---
description: Read when a text may be longer than its place (a title beside buttons, a label with its value, a name in a list), when the lint `text-fit` fails, or to measure whether the texts on an app's screens fit.
---
# Text that fits

A text never leaves the fill it stands on and never lies over what is beside it, whatever the name, the language, the
window and the text size. Where it has no room it does one of two things, and who said it decides which:

| Who said it | Where it has no room | Examples |
|---|---|---|
| The app itself | It wraps, and what holds it grows. It is never cut | a button, a tab, a heading, a note, a state, an error, a setting's value |
| Someone or something else, and what is read before it is allowed | It wraps too | a message, a question, the command or the files an approval is about |
| Someone or something else, as a name or a preview | One line that ends in "…", and it can be read whole somewhere | a bot, a task, a file, a path, a computer, a model, a list's last message |
| The same, where somebody tells one from the others by it | It wraps | the bots a group has or [can take in](../ui-conventions/new-bot-and-group.md#a-new-group), and their computers |

Two exceptions: the hint in an empty field of one line may end in "…", since it goes with the first letter typed; and so
may **Planning · read only** under a plan thread's title, on the iPhone, whose bar has one line for it, and on Android from
a text size of 1.5 times, where its three lines lay over the messages
([the title on the phones](../../features/work/in-the-apps.md#a-threads-page)).

## What gives way first

1. **Names, before what the app says.** Buttons, icons, states and numbers keep their room; an icon is never squeezed.
   A name that stands first in its row has to be told to give way: it would push what follows out of sight.
2. **What stands at the end of a row** (a value, a picker, a button) stays beside the row's words while they keep about
   eight letters' width (the phones: 8 em) or a few words' (the desktop: 12 em). Otherwise it goes under them, as wide as
   the row. A leading picture stays where it is, beside both. In the terminal's access rules the level and its default
   stay beside a rule only where all of it shows whole; otherwise they stand after it, over the lines that takes
   (`mcp_access::row`).
3. **A name where not even a word has room** goes whole: a letter and "…" say nothing. So does a word of the app's own
   in a bar of a fixed height, where an icon or the tab says it too, as soon as it doesn't fit (a list's title beside its
   buttons, "2 connected" under it): desktop `truncate="whole"`, Android `goneWithoutRoom(whole = true)`, iPhone
   `ViewThatFits` with nothing as its last choice.
4. **Two buttons that don't fit side by side** stand one under the other, or on a next line, together. So do the labels
   of a segmented choice, as soon as the longest word of one has no room in its share.

## Reading the whole

- **Desktop**: the pointer on a cut text shows the whole in the system's tooltip, by itself (`lib/cut-text.ts`), a field's
  hint and content too, a password never. Write no `title` for it.
- **Phones**: the page or the details it opens show it whole, and VoiceOver and TalkBack read it whole in place.
- **Terminal**: the picked row's words show whole under the list, and what is longer than the window scrolls to the
  picked row or the field in use; PageUp and PageDown read on.
- **The field a group's name is typed in** wraps on the phones and the desktop, so a long name is read whole there. It
  stays one line of text: Return ends the typing, and pasted line breaks become a space (`OneLine` on the phones,
  `oneLine` in `shared/one-line.ts` on the desktop). After such a paste the iPhone puts the cursor at the name's end, and
  Undo doesn't take the paste back; on the desktop only dropped or dictated text moves the cursor there. The terminal's
  field is one line that moves with the cursor; it keeps a pasted line break and shows it as a space.

## What to write

| | One line that ends in "…" | A row with something at its end | Words that may part |
|---|---|---|---|
| Desktop | `<Text truncate>`, `"first"` or `"whole"` ([which is which](../../guides/desktop-styles.md#text-that-fits)) | `ValueRow`; else `<HStack wrap>` around `grow="words"` | `<HStack wrap>` |
| iPhone | `.lineLimit(1)`, and `.layoutPriority(1)` on what keeps its room beside it | `ValueRow`, `SettingLine`; else `WordsRow` | `WrapLayout` |
| Android | the `design` module's `Text` with `maxLines = 1`, and `Modifier.weight(1f, fill = false)` where something follows it in a `Row` | `ValueRow`, `SettingLine`; else `WordsRow` | buttons and controls `SideBySide`, words `FlowRow` |
| Terminal | `put`, `rput` (at the right) | `rput` first: it says where the words must end | `put_text`, `text_lines`; a page: `paged`, a short form on it: `FormRows` |

Everything else wraps by itself: a plain `Text` on every client, the buttons, tabs and segmented choices of the shared
components (all as tall as the tallest), a picker's value over at most two lines, a terminal sheet's row of keys. In a
terminal window too low for all of its keys a sheet leaves out whole ones ("…") before the last, which closes it.

**Large text.** The phones follow the system's text size all the way. What can't grow in height keeps one size or grows up
to a limit, so its words stay in it: the bar over a chat, a widget and a list's own header (iPhone `.fixedTextSize()`,
Android `FixedTextSize { }`), the number in Android's usage ring (1.4 times; 100 keeps its size), a thread's title under
the iPhone's bar (up to `xxLarge`), and a sheet's header (iPhone up to `xxLarge`, Android 1.3 times). A sheet's title takes
the lines its header has room for: one in the iPhone's system bar, two in our own there, up to three on Android, whose
header grows with them so that the title stays clear of the sheet's handle (`HeaderTitle`). A symbol
in a slot of a fixed width keeps its size too: `.fixedTextSize()` before the `.frame`. Nothing else takes them.

A width meant for words grows with them: iPhone `@ScaledMetric(relativeTo:)`, Android `Type.body.ems(8)`. Android hardly
enlarges a text that is large already, so take the size of the text first and then times its count, never a font size
as large as the width. A line's height there is `Type.body.line()`, for the same reason.

## What is checked

- **How it is written**: Stylelint and ESLint `text-fit` on the desktop ([the lint](../../guides/desktop-styles.md#the-lint)),
  the repository's `text-fit` on the phones and clippy in the terminal ([rules](../../guides/clean-code/lint-rules.md)).
  Each finding names what to use instead. An exception says why where it stands.
- **How it comes out in the terminal**: its [host tests](../../guides/test-stack/host-tests.md) measure every page and sheet
  with each change of it.
- **How it comes out in the apps is measured only when someone asks** ([why](../../guides/ui-screenshots.md#why-by-hand)),
  so look yourself at a text you add or move, with a long name in a narrow window. After a change to a shared piece that
  holds text, measure every pictured screen, with long names, in narrow windows, large text and the languages with the
  longest words (the iPhone's in English):

  ```sh
  node tools/ui-screenshots/text-fit.mjs desktop                          # on any computer
  node tools/ui-screenshots/text-fit.mjs ios                              # on a Mac
  python3 tools/run-long.py -- 'node tools/cloud-tests.mjs --text-fit'    # Android, in the cloud: commit and push first
  ```

  Each names the screen and the words that don't fit and leaves a picture. [What it finds, what to do about it and what
  it can't see](../../guides/ui-screenshots.md#text-that-fits).
- **Three places on the desktop are still measured in CI**, by the e2e spec that tests each (`textProblems`): the window's bar
  (`title-bar.spec.ts`), a conversation's capsule in a chat (`conversation.spec.ts`) and an answered request's line
  (`whole-request.spec.ts`).
