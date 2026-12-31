---
description: Read when you change how the iPhone or Android settings show a bot's agent, fallbacks, threads' agent or dreaming's agent.
---
# Agents and fallbacks on the phones

What the rows say and what a fallback does is in [agent fallbacks](../agent-fallback.md#apps); this page is how the iPhone's and Android's settings show it.

## The row

Every agent of the settings (the bot's own, a fallback, the threads', dreaming's) is one row, `AgentRow` on iOS and Android: its logo (dimmed while its login rests), its name, "login · model · effort" under it, **In use**, "Resets 3:00 PM" or why it rests ("Signed out") at the right, and a chevron. The desktop's and the terminal's rows, and what VoiceOver and TalkBack read on this one, give a time for every rest and no reason ("Resting until 3:00 PM").

A fallback is touched and held to drag it to another place; VoiceOver and TalkBack have Move up and Move down.

## The panel

A tap opens the message box's model panel (`ModelPanel`) on that agent:

- **Its title's menu** picks the agent and login. A login whose model list hasn't come can't be picked and says so. On the iPhone the menu opens from the agent's name, not from the login under it (the system's title menu).
- **In a conversation** (the message box of a chat or thread) another login in that menu only shows its models, as in the desktop's rail: what runs changes once one of them is picked, since a switch ends the agent's session ([#1605](https://github.com/leepokai/Codync/issues/1605); `pickModel` here, `browses` in the desktop's `ModelPicker`). A settings form and a new thread take the login at once.
- **A login or a model that rests** says "Resets 3:00 PM" at a usage limit and why it can't answer otherwise ("Signed out", "Provider refused"), in the words of the row above: a time there would read as if waiting were enough. The iPhone says a model's on the model's own row, Android beside its login, after the model's name.
- **Under the settings card**, a line says until when the whole login rests, whatever the reason ("Usage resets 3:00 PM", "Resting until 3:00 PM"): in the chat's panel and those of the bot's own, the threads' and dreaming's agent, not in a fallback's or a thread's.
- **A model another step runs** on the login says "Already in this list".
- **A custom agent's command** is typed above the list.
- **Remove fallback** ends a fallback's panel, apart from the settings card, so the effort's slider and it aren't mixed up. The row goes once the panel has closed.
- **A pull** reads the models from the agent again, then the Permissions row's own list.

## The cards

- **Agent**: `AgentSettingsRows` adds the **Permissions** row under the bot's own and the threads' agent. Its modes are a list of their own, asked for with the bot's id: only Antigravity's Turbo belongs to one bot.
- **While a fallback runs**, the bot's own agent has the status row's short words under it ("Usage limit"; "Using Codex" too when no row is marked In use) with **Switch back**. The whole sentence is its accessibility label.
- **Fallbacks**, **Threads** (the Thread settings switch and the threads' agent) and **Threads' fallbacks** are cards of their own.

`agent_panel_opened` (`place`) and `fallback_removed` report the panel and the button.
