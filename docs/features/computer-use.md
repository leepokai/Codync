# Computer use

Bots with **Use the computer** on get the built-in `computer` MCP server (`codync-host mcp computer`, `host/src/mcp.rs`). Every agent sees the same server; the host lists its tools and runs every call (`computerTools`, `computerCall`, loopback only), so Codync's rules apply whatever the harness:

- One session at a time: the **computer lock**, one per computer, on the host that owns the screen (`screen/lock.rs`), so a bot or thread working on a request from another computer over [codync-network](codync-network.md) obeys it too. A session (a bot's chat turn, or one of its [threads](work.md), which get the `computer` server when their bot has computer use) takes it at its first `computer` call and holds it until that turn ends or is stopped (`Hub::end_turn`), or until it starts waiting on the user (an approval card, a sign-in, which can last hours: `Hub::set_runtime` gives it back on the move to `needsYou`); a choice card or a thread's `send_message` to `coordinator` returns at once, and the turn that asked keeps the computer until it ends. A thread uses it only while its bot has computer use on (`computerCall` checks both; host start aligns threads saved before). A `computer` call still running keeps it for its session through all of these until the call ends (`Holder::calls`, held by the `lock::Call` it runs with), and only then gives it back: a release asked for meanwhile is remembered (`Holder::released`) and frees it when the last running call ends. A waiter then takes it within two seconds of that; the holder, once answered, takes it again at its next `computer` call, waiting in turn (with the same activity) if another session took it meanwhile. Another session's call waits for it up to two minutes, its chat's activity reading "Waiting: Mika is using this computer" ("A thread of Mika" for a thread), then is refused with the same name; once it has the computer it checks its bot's **Use the computer** again (on macOS Remote screen too), and one turned off meanwhile is refused and gives the computer back; a call whose own turn ends (Stop) while it waits is refused at once and never takes the computer, even if it comes free (the wait is bound to the turn it started in); clients show the holder's bot as using the computer (`agentBot`, a thread's bot for a thread). A holder whose turn is no longer running (its actor died, or a call came between turns) keeps it only 20 seconds past the end of its last call, so nothing deadlocks. The host is the holder: nothing is held across a host restart.
- A bot with computer use takes its routine runs and other bots' requests as tasks in its [box](work.md#other-sources), like any bot: each thread that works one takes the computer lock as any session does, so they use the screen one at a time while the chat stays free.
- While a phone has taken over Remote screen, bots may only use tools that look. Turning Remote screen off ends a takeover but not the computer lock: a bot keeps it wherever it may go on without Remote screen (everywhere but macOS).
- `type_login` types a saved login only into its own site or app, and a password only into a password field. The agent never sees the value.
- The harness's own approval rules still apply to each call.

## Computer access setup

Desktop onboarding includes **Computer access**, also available from **Settings → Computer access** and the tray's **Set up computer access…** action. Users can choose **Set up later** and keep using chat. Setup choices stay on this installation.

The desktop setup uses a compact device header and one outlined permission group, matching the toolbar and composer outlines. Rows distinguish ready, current and waiting steps; host and setup errors appear before the checklist. This requested outline is an exception to the default borderless filled-card rule. The shared Electron layout applies to macOS, Linux and Windows. iOS and terminal retain their existing status and setup guidance: neither runs this local graphical permission onboarding, so their layout is unaffected.

- macOS: explicitly enable the background helper, then request Screen Recording and computer control. Depending on macOS, control is listed as **Device Control and Data Access** or **Accessibility**. Setup identifies the exact helper name. Codync Screen includes the Codync icon for system permission lists. A fresh installation registers the helper only when enabled; existing registrations are maintained across updates.
- Opening setup, starting the macOS helper and returning from System Settings only check grants. Native prompts require an explicit setup action through local-only `requestScreenPermission`. The helper refuses to start the embedded driver until both grants are present. Newly granted screen recording triggers the existing helper restart mechanism.
- The page shown is kept in the `accessOnboardingPage` pref, so when macOS quits and reopens the app for a permission (Quit & Reopen) setup picks up on that page, or on the first later page still missing its permission once the helper answers again (`resumedPage` in `lib/access-onboarding.ts`, `views/computer-access/use-access-page.ts`). Finishing setup, or going back from its first page, clears it.
- Linux: setup opens the system screen-sharing portal for a display, mouse and keyboard, whether Remote screen is on or off (the host starts Codync Screen for it). One session serves bots and viewers. The helper quits with the host that started it, so a host restart (an update, a crash) ends the session; where the desktop gave a restore token (GNOME 46) the next helper opens it again by itself, with no dialog, and where it didn't (GNOME 42, KDE 5.27) someone at the computer approves again. If the desktop forgot the approval after all, that shows at most one dialog nobody asked for: dismissed, the token is deleted and only setup asks again. A plain X display without portals (`$DISPLAY`, such as a cloud computer's Xvfb) needs no setup: the helper shares it as soon as it runs. Denied or partial grants can be retried.
- Windows: computer-use bots need no macOS-style grants. Setup explains that phone screen viewing is not yet supported.
- iPhone: pair through QR / Ask Access, with no SSH configuration. The viewer explains missing permissions and points to setup on the computer. Capture-only access allows viewing; takeover remains disabled until input is allowed, and revoking input exits takeover.
- Terminal UI: the bot editor shows current helper/permission status and points to **Computer access**. System Settings, background-service registration and portal choosers require the graphical desktop, so the terminal does not issue those prompts. Status follows host events.

Desktop setup polls read-only status while open and checks again on focus. Opening Settings never counts as a grant. Failures retain retry and Settings actions; completion requires actual platform-specific status. Skipping grants no permissions. Older clients ignore the additive `permissionApp` status field.

## The driver

The tools come from [cua-driver](https://github.com/trycua/cua) (MIT), which works on apps in the background: by accessibility element where it can (`element_token` from `get_window_state`), by pixels posted to the app otherwise, and in the foreground only when a call asks for `delivery_mode: "foreground"`. The user's cursor and front app stay theirs.

The `codync-computer` crate (`host/crates/computer`) talks to it: the tools offered, what an agent reads of a result, and the daemon on Windows and Linux (`cua/`), with no Codync rule in it. `host/src/screen/cua.rs` gives it each bot's session and, on macOS, the way through Codync Screen. Telemetry and update checks are off.

- **macOS**: Codync Screen runs `cua-driver mcp --direct --embedded` on its own stdin and stdout and relays the host's `driverTools` and `driverCall` to it as MCP `tools/list` and `tools/call`. One driver process serves every bot, each in its own driver session: the host sets every call's `session` argument to `codync-<bot>`, whatever the agent passed, so one bot's window snapshots and zoom never replace another's (`cua::in_session`). It exits when Codync Screen does (its stdin closes) and starts again on the next call.
- **Windows and Linux**: the host starts one daemon for every bot on first use, stopped with the host (`CUA_DRIVER_PARENT_LIVENESS_STDIN`: its stdin closes when the host ends, crash included), and speaks its line protocol with the session `codync-<bot>`: on Linux on a socket in a folder only this user can open (`codync[-dev]-cua`, mode 0700, in `$XDG_RUNTIME_DIR`, else in Codync's data folder), on Windows on a named pipe with a random name.

### Who can reach the driver

Whatever reaches the driver acts on the computer with its access, past the host's checks: the bot's *Use the computer* switch, a plan thread's look-only rule and `type_login`'s field check. So the driver is reachable only through the host:

- **macOS** is where this matters: the driver acts with Codync Screen's Screen Recording and Accessibility grants, which no other process of the user has (that is why Codync Screen, not the host, holds them). The driver has no socket at all: only Codync Screen holds its pipes, and Codync Screen answers only a host whose code signature it checks (below). Before 2.62.0 the driver listened on `$TMPDIR/codync[-dev]-cua/cua.sock`, which any process of the same user, an agent's shell commands included, could connect to and drive the computer with those grants.
- **Linux and Windows** have no OS gate: any process of the user can already capture the screen and send input there (X11, `SendInput`), so the driver adds nothing such a process couldn't do itself. Its endpoint is still kept from other users: the Linux socket's folder is the user's alone, and a Windows pipe created without a security descriptor lets only its owner, administrators and SYSTEM write to it; its random name keeps another process from adding an instance under a name it guessed. Keeping the user's own agents off the screen there is `codync-sandbox`'s job.

`screen.sock` itself is checked both ways ([remote screen](remote-screen.md#who-is-on-screensock)). What these checks can't stop is a process that can write Codync's data folder and so change the host's settings themselves; hiding that folder from agents is also `codync-sandbox`'s job.

| | Who starts the driver | Permissions |
| --- | --- | --- |
| macOS | Codync Screen (`apps/screen-macos/Driver.swift`), spawned directly with `CUA_DRIVER_EMBEDDED=1` | Codync Screen's Accessibility and Screen Recording grants: macOS attributes the child to it, so the user grants nothing new and the driver never prompts |
| Windows | The host, from beside `codync-host.exe` | None; windows running as administrator are out of reach |
| Linux X11, Sway | The host, from beside `codync-host` (`DISPLAY` filled in when the service has none; Sway gets `CUA_DRIVER_RS_ENABLE_WAYLAND=1`) | None |
| Linux GNOME, KDE, other Wayland | Not used: bots get the [portal tools](#gnome-and-kde) instead | The desktop's sharing approval, the same one Remote screen uses |

On macOS, Codync Screen is the only holder of Screen Recording and Accessibility; the host never gets them. macOS attributes a child process to its responsible app, so grants held by the host would pass to every shell command an agent runs (an install script calling `screencapture`), past **Use the computer**, plan threads' look-only rule and `type_login`'s checks; held by Codync Screen, an agent's own commands get none of them. Which bot may use the computer is the host's decision; Codync Screen only executes.

On macOS, windows on another Space have no accessibility tree, so background actions there are refused; the driver says so and suggests `delivery_mode: "foreground"`.

Computer use needs Remote screen on only on macOS. Everywhere else the two are apart: Remote screen's switch only decides whether people can watch. On Windows and on Linux X11 and Sway the host runs the driver itself, with no Codync Screen at all; on GNOME and KDE Codync Screen also runs while Remote screen is off, as long as a bot may use the computer (`wanted` in `screen/helper.rs`), and the host refuses every viewer. The host's screen state says whether bots can act now (`computerUse`: always on Windows and Linux X11/Sway; on GNOME and KDE once Codync Screen runs with the desktop's approval; on macOS once it runs with both grants and Remote screen on), `capabilities` says why not, and the bot editor's toggle explains it. A call refused for any of it, or for the bot's switch, is counted as `computer_refused`.

Beside `computerUse` the screen state has `capabilities`: for bots (`computerUse`) and for viewers (`remoteScreen`) a `level` (`full`, `partial`, `unsupported`), the `reason` when it isn't full, and as `detail` the package or version it is about (`screen/capability.rs`; [every reason](../plans/computer-use-split.md#capability-model)). On Linux the host asks `codync-screen --check` once a minute what it lacks, connected or not (one that already shows the X display is asked with `--check x11`, so no portal package counts). Every client words the reasons itself, the same on all (`ScreenCapability.swift`, `ScreenCapability.kt`, `screen-capability.ts`, `tui/view/computer_access.rs`): two rows per computer, and the note under **Use the computer**, which can't be turned on only where the computer can't do it at all (no display, no portals, too old).

### GNOME and KDE

Bots get a smaller set of tools there (`screen/portal_tools.rs`): `screenshot`, `ui_tree`, `click`, `move`, `drag`, `scroll`, `type`, `key`, `open_app`, with positions in screenshot pixels. Codync Screen holds the one portal session (`codync_computer::portal`, `apps/screen-linux/src/control/`) and answers two requests for bots, `screenshot` and `input`; the host reads the accessibility tree and opens apps itself.

- A screenshot is a frame of the same stream clicks go to, so a click lands where it was seen. A display's points are what its clicks count in: on GNOME the pixels of that stream, on KDE the desktop's logical pixels (its `desktop` says where it is and how many points make a logical pixel, for the tree's frames).
- The portal refuses a position past the monitor's size in logical pixels, though GNOME counts positions in the stream's pixels. With fractional scaling that puts most of a scaled monitor out of reach, so the rest of the way is a relative motion (`codync_computer::portal::input`). Measured on GNOME 46 at 150 % and 200 %.
- A call right after a restart waits up to 15 seconds for the session to be opened again. Without an approval it is refused, saying what to do, and the first refused call puts one notice in that bot's chat until the approval is back.
- **Where Remote screen had been turned off** before bots stopped depending on it, the first start with this version turned **Use the computer** off for the bots that had it and told each one's chat (`screen/once_off.rs`, once per computer), so no bot gained access nobody gave it.

Known limits: GNOME 42 and KDE 5.27 ask again after every restart; KDE's accessibility frames and clicks at mixed scales are untested; whether a locked screen ends the session, and what follows, is untested.

## Tools


The host offers 16 driver tools (`packaging/cua-driver/tools.mjs` lists them): `list_apps`, `list_windows`, `get_window_state`, `get_desktop_state`, `zoom`, `launch_app`, `click`, `double_click`, `right_click`, `drag`, `scroll`, `type_text`, `press_key`, `hotkey`, `set_value`, `invoke_menu`, plus `type_login`. Left out: `bring_to_front` and `kill_app` (they take over or end the user's apps), `clipboard_read`, the `browser_*` tools (each browser asks for Automation separately), and the driver's configuration, recording and session tools.

Descriptions come from the running driver, so they match the platform; when it can't start, the host lists the copy in `host/crates/computer/src/cua/tools.json` and each call explains why it failed. Results pass through as MCP content. When the text is only a summary, the structured data follows as JSON; window snapshots add how to spell element tokens (`<snapshot_id>:<index>`).

`type_login {login, field, pid?}` (`screen/login.rs`): the focused control of that app is read (app, page URL, secure field), the host checks it against the login, then types through the driver into that app in the background (macOS) or into the checked front window (Linux); the driver's reply is not passed on. On Windows the host itself writes the value into the control it checked.

Codync Screen reads the control on macOS (`focusedField`). On Linux the host reads it itself over AT-SPI (`codync_computer::atspi`: `bus.rs`, the tree walk and its refusals in `tree.rs`, tested on a fake tree), so `type_login` works without Codync Screen on X11 and Sway; it reads what Codync Screen used to:

- The control with keyboard focus in the active window (Linux has one focus, so `pid` can't pick another app), and its app's AT-SPI name.
- A password field is one whose role is `PasswordText`.
- The nearest `DocumentWeb` around the control is its page, by its `DocURL`; a web document that doesn't say its address refuses the call (it is never checked as the app instead). An app that doesn't answer within 10 seconds refuses.
- The driver (X11, Sway) or the portal session (other desktops) then types into the front window it checked.

Windows has no Codync Screen, so the host reads it with UI Automation (`codync_computer::uia`):

- Windows has one keyboard focus, so the app must be in front: a `pid` that isn't the focused control's process is refused.
- The app is the program's file name (`msedge`, `slack`).
- Every UI Automation document of a browser engine (Chromium, Gecko) around the control is a page (a text editor's "document" is its text, so it doesn't count), and all of them must be the login's site (a frame from elsewhere is refused, and content that only claims to be a document can't stand in for the page around it). A document that doesn't say its address refuses the call.
- A password field is one UI Automation reports as `IsPassword`.
- The value is set on that same control (UI Automation's value pattern, replacing what's in it), not typed, so focus moving after the check can't send it elsewhere and it never reaches the driver. A control that doesn't take a value is refused.

## Packaging

`packaging/cua-driver/driver.json` pins the release and the SHA-256 of each archive; `fetch.mjs <target> <dir>` downloads, checks and copies the executables with `cua-driver.LICENSE`:

- macOS: the `Screen` target's *Embed cua-driver* build phase puts it in `CodyncScreen.app/Contents/Helpers/`. electron-builder leaves its Developer ID signature alone (`mac.signIgnore`).
- Windows: `tools/native-host.mjs` puts `cua-driver.exe` and `cua-driver-uia.exe` next to the host in `resources/`.
- Linux: the host release archive carries `cua-driver` (needs libX11, libXi and libxkbcommon, and glibc 2.30: checked on Ubuntu 22.04, glibc 2.35, for both x86_64 and arm64 builds of 0.34.0); `install.sh`, Homebrew and `codync-host update` put it next to the host.

Updating the driver: change `driver.json` (version, tag, assets and sums from the release's `SHA256SUMS`), run `node packaging/cua-driver/tools.mjs <path to the new cua-driver>`, check the tool list diff, and run the checks below.

## Verification

- Host: `cargo test` covers the tool list, result shaping, the line protocol, Remote screen's switch on each system, the one-time step, takeover, the computer lock and the `screen.sock` peer check (`screen/peer.rs`: an unrelated process of the same user is refused). Codync Screen: `swift test --package-path apps/screen-macos-tests` checks its host check against another real process, logs a host it keeps refusing once per ten minutes, and drives its driver relay (`Driver.swift`) against a stand-in MCP script: answers matched to calls, a driver error, a driver that never answers `initialize` or refuses it (stopped, and the next call starts a fresh one), one that quits mid-call (restarted), and calls arriving around a stalled start leaving no second driver running.
- macOS, no back door: while a bot uses the computer, no `cua.sock` exists under `$TMPDIR` and `lsof -p <cua-driver pid>` shows only pipes.
- macOS: with a fresh build, ask a computer-use bot to read a background app's window and click a control in it. The front app must not change and macOS must not ask for any new permission. Take over from the phone mid-task: actions stop, looking still works.
- Windows and Linux X11: the same task; Linux GNOME still gets the portal tools.
- GNOME without a login or a monitor: `python3 -I apps/screen-linux/e2e/gnome.py <codync-screen>` starts a headless GNOME, approves the dialog, checks where clicks land, restarts the helper (46 and later: shares again with no dialog; 42: waits; an approval the desktop forgot: one dialog, reported as waiting for a person) and repeats the clicks at 200 % with fractional scaling. `screen-linux.yml` runs it on Ubuntu 22.04 (GNOME 42) and 24.04 (GNOME 46).
- `type_login` into a test site's password field, and a refusal for the wrong site or a non-password field.
