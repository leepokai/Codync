---
description: Read when you change the "Created bot …" line in a manager's chat, or how a client opens the new bot from it.
---
# The line of a bot just created

When a bot that [manages the team](../bot-collaboration.md) creates one, its chat says "Created bot Security Analyst".
That line opens the new bot's own chat, where the user most often goes next.

The host puts the new bot's id on the notice as `createdBotId`, next to its `text` (`chat/manage.rs`, host 2.67.0+). An
app that doesn't know the field, or a line from an older host, shows the words alone.

| Client | How it opens |
| --- | --- |
| iPhone, Android | A tap on the line (`created-bot-notice`) |
| Desktop | A click (`CreatedBotNotice.tsx`) |
| Terminal | Pick the line (`v`), then `↵`; the line says so |

- The line opens only while the new bot is there: once it's deleted, every client shows the words alone.
- A [thread](../work.md) that creates a bot has the line in its own transcript, where it stays words on every client:
  its page may lie over another bot's chat, a sheet or the Threads list.
- "Updated Reviewer: …" opens nothing: the bot was there already.
- `created_bot_opened` counts the lines opened.
