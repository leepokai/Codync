---
description: Read before changing the desktop app's menu bar or tray icon, when it shows, or how a Mac user hides it and gets back to the window.
---
# Menu bar icon

`Tray` (`apps/desktop/src/main/tray.ts`) owns the icon and its native menu; what the menu looks like is in
[UI conventions](../../design/ui-conventions.md#desktop-menu-bar-tray). Part of the [desktop app](../desktop-app.md).

## Hiding it on a Mac

**Settings › General › System › Show in menu bar**, on by default, is kept in the main process's preferences
(`showInMenuBar`), so it holds across launches.

- **Off** (`Tray.setShown`) destroys Electron's tray at once. The app and its host keep running, and the window still
  sends its summary, so **on** makes an icon with the current menu and, if something waits, the attention dot.
- **The switch shows what the main process answers** (`app:showInMenuBar`): whether the icon exists, not what was asked for.
- **The way back is opening the app again**: macOS's reopen (`activate`) and a second launch (`second-instance`) both
  call `openChat`, with **Show in Dock** off too. A headless run showed both reach it; the window coming up on a real
  screen with neither icon there is unverified.
- **The switch isn't in the icon's own menu**, unlike Show in Dock: an icon that removes itself leaves no way back
  where it was.
- Switching it sends [`menu_bar_icon_shown`](../../reference/analytics-events.md).
- `apps/desktop/e2e/menu-bar-icon.spec.ts` hides and shows it. It skips itself off macOS, so no test checks that the
  switch is absent on Windows and Linux.

## Limits

- macOS only: Windows and Linux always make the tray icon and draw no switch.
- While it's hidden, the menu bar has no attention dot. A device asking for access still counts on the window's Computers entry.
- While it's hidden, what only its menu offers is out of reach in the app: turning **Enable remote screen** off,
  **Uninstall host service** (`codync-host uninstall` removes the service too), **Open log**, and **Restart host** while
  the host runs well. Show the icon again to use them.
