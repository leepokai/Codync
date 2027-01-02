---
description: Read before you change how the desktop app lists, reaches or installs an SSH computer, or when one shows offline or not installed.
---

# Desktop: computers, approvals and SSH

The desktop app attaches this computer's host and its SSH computers over loopback; they
follow into whichever account is active. The account's Codync Cloud computer is attached over the relay's
encrypted channel, while the window is in use ([desktop app](../../architecture/desktop-app.md)). The account's other
computers are not reached directly, so their "Ask for access" rows show status only. An older copy of a computer the app uses shows
*Older copy · last seen …*. Every offline row has *Remove from account* (`DELETE /v1/computers/{id}`,
confirmed first), except the Codync Cloud computer, which is deleted in its own section (the cloud refuses to take
it out of the account), so a computer that was reset or given away can be cleaned up even when its
name changed. Offline may only mean asleep, so the dialog says what removal does: account-approved
devices lose access, and the computer's own app doesn't add it back by itself. The phones have no
such action: removing a computer from the account takes the desktop app (or `codync-host cloud --leave`
on that computer), and phones manage only their own access (pair or forget, revoke, ask). See [desktop app](../../architecture/desktop-app.md).

**Computers & devices** (Settings) shows, for this computer and each SSH computer:
*Reach from anywhere* (`setCloud`, on/off; the host's build decides which cloud; when the host's
`cloudStatus` says `joinsAccountOnEnable`, read from what it saved since the status names no owner or
relay with the cloud off, turning it on first asks: *Add to account* turns it on too, *Use your own
relay* turns it on and keeps this identity from being asked about (`keptOutOfAccount`) until the address is saved; older hosts just turn on),
*Relay address* and, for a private relay, a write-only *Relay token* (`setCloudUrl`; the
host's `cloudStatus` says `relay: "private"` and `tokenSet`, and there the account rows are hidden
and nothing asks about an account; the information button beside *Relay address* opens the manual's
[Your own relay](https://codync.dev/docs/remote-access#your-own-relay), and only the desktop has it, since the phones
and the terminal UI have no field for this address), *Add to account* (claim: `POST /v1/claims` → loopback `claimSign` → complete) and
*Remove from account* (`unclaim`), a pairing QR, and, for this computer only, the computers it can use (its SSH computers, each with its own settings) and the devices that can use it, with revoke.
Signed in, the app asks once per host identity whether to add this computer to the account
(`JoinAccountPrompt`, `lib/join-offer.ts`); an identity that was already in the account and was
removed (here or from a phone) isn't asked about again, only added through *Add to account*. Signed in with a different account than the one this
computer is in, the app asks once to move it (`mayOfferMove`): *Move here* leaves the old account
(`unclaim`, which revokes that account's grants) and claims it for this one; *Keep it there* is
remembered for this account (`keptOutOfAccount`). Out of an account, by any path, the host turns
cloud assistants off and the 6-digit check back on (`cloud::pull`). Signing out never removes
the computer from its account. The section below, *Other computers in your account*,
lists only the account's other computers. A device asking for access raises the menu bar dot
and opens the approval sheet with the 6-digit code; Approve stays disabled until the device
revealed its code.

SSH computers use the system OpenSSH (`apps/desktop/src/main/ssh.ts`): `ssh -G` to
resolve the target, `ssh-keygen -F` against `~/.ssh/known_hosts` and
`~/.codync/ssh_known_hosts`, a fingerprint confirmation on first contact (no proxy; the key comes
from `ssh-keyscan`, on Windows from `ssh` itself, since its `ssh-keyscan` can't negotiate with current servers),
`codync-host info --json` for the identity and loopback token, then
`ssh -N -L 127.0.0.1:<free port>:127.0.0.1:<remote port>` with keepalive and backoff.
The host there answers only its own user's programs ([on one computer](../../architecture/connections/on-one-computer.md)),
so a profile signs in as that user. A Mac has to be reached through macOS's own SSH server: a tunnel through
Tailscale's comes from a program of root's, which the host on a Mac refuses.
The tunnel is up once the host's `/health` answers through it: `tunnelHealth` (`main/ssh-tunnel-health.ts`) gives it 60 s,
signing in included, and each question 10 s, since a jump host can take seconds to pass one on.
A tunnel silent for that long ends the attempt with an error, and the next one waits its backoff; one whose ssh exits is
opened again at once on another port, up to three times. A retry goes back to *connecting*, so the first error shows for
a second at most. Only the tunnel gets the minute: the steps before it keep their own limits, 5 s without an answer for
`ssh-keyscan` at first contact and 30 s for each sign-in command, so a link slower than those fails there.
`apps/desktop/e2e/ssh-slow-link.spec.ts` walks a slow, a silent and a dropped tunnel through a local `sshd` behind a
delaying proxy (`e2e/ssh-computer.ts`; not on Windows). It simulates the slow link: no spec goes through a real jump host.
A changed host key or a different computer ID blocks the connection. Sign-in is key or
ssh-agent only (`BatchMode`: nothing prompts for a password or passphrase); a refused key
stops with a message instead of retrying. The remote command searches Homebrew,
`~/.local/bin` and the Mac app bundle for `codync-host` too, since `sh -l` doesn't read
`~/.zprofile`.

A computer that doesn't answer is offline, never "not installed". ssh's `ConnectTimeout` covers only the TCP
connect, so a computer that sleeps or drops off the network mid sign-in hangs ssh until `run` kills it (30 s, status
-1): that, ssh's own 255 and an empty host-key scan retry with backoff (1 s doubling to 30 s, jittered; the user's
*Connect*, or *Reconnect* on the computer's heading, starts over at once). Only a session that ran and found no host (exit 127, or 0 with no identity) means
*not installed* (`readInfo` in `main/ssh-parse.ts`), and only for a computer that never connected: one whose
`computerId` is remembered keeps retrying (`hostMissing`: "codync-host on {name} isn't answering", which names
`codync-host install` for a host that was really removed), since a host mid-update or a computer still waking looks
the same. While its tunnel reconnects (connecting or retrying), a remembered computer stays in the window's list with
its bots, as **Offline** (`sshComputers` in `shared/ssh-startup.ts`; its store reads an `AwayTransport` and restarts
its stream when the tunnel is back); Disconnect, Remove or a stop that needs the user (failed, confirm host key) takes
it out, back to a pending row with its reason (`sshPending`). A second profile of the same computer never replaces
the one whose tunnel is up. `ssh_connect_problem`
(`unreachable`, `tunnel_silent`, `host_missing`, `not_installed`) is sent once per change of reason.

At launch, with an SSH computer saved, the app removes tunnels a crashed or force-quit copy left behind.
Unix uses `pkill` with this app's exact data directory and `ssh_known_hosts` path,
so development sandboxes stay separate. Windows inspects native OpenSSH
processes and terminates only tunnels whose executable and quoted known-hosts
path match this app. It reads them through PowerShell with a plain `-Command`: antivirus
software can take a program that starts an encoded one for malware (repo-lint `encoded-powershell`). It uses Windows' OpenSSH Client feature and the device's
existing SSH config and agent.

Every connection that signs in (the probe, the identity command, the install steps and the tunnel) puts the
post-quantum key exchanges the local ssh has ahead of the host's `ssh -G`-resolved `KexAlgorithms` (`^` and only
those when nothing was resolved): `mlkem768x25519-sha256` (OpenSSH 9.9+), then `sntrup761x25519-sha512@openssh.com`
(8.5+). `ssh -Q kex` says which it has, asked once per run of the app and again when it didn't answer (`signInKex` in
`ssh-process.ts`); a name it doesn't list is left out, since ssh refuses to start with one it doesn't know. The client's
order decides the key exchange, and not every ssh puts these first by itself: macOS' `/etc/ssh/crypto.conf` starts with
classical `ecdh-sha2-nistp256`, and OpenSSH 8.9 (Ubuntu 22.04) with classical `curve25519-sha256`. Carrying the
host's resolved list behind them keeps any legacy algorithm the user's `~/.ssh/config` enabled for an older server, and
a server without either gets the next exchange both sides have. An ssh with neither, as Windows' built-in one, keeps
its own order. `ssh_kex_gap` reports a sign-in that named none.

The remote shell decides the command lines. Before asking for the identity, the app sends one probe,
`echo %OS% $env:OS`, that `cmd.exe`, PowerShell and a POSIX shell all accept and answer differently
(`remoteShell` in `main/ssh-command.ts`), and keeps the answer per profile (`main/ssh-shells.ts`) until the
profile is edited or the identity command fails, so a changed default shell is probed again.
A Mac or Linux computer gets `sh -lc 'codync-host info …'`. A Windows computer (OpenSSH Server: `cmd.exe`
by default, PowerShell when the admin changed it) gets the same `codync-host info --json --port N` with
`%LOCALAPPDATA%\Programs\codync-desktop\resources` appended to its PATH, because the desktop app's
installer puts `codync-host.exe` there but not on PATH; a missing host exits 127 there too. The tunnel runs no
remote command, so it is the same `-L` forward everywhere. Codync has no installer to run over SSH on
Windows (the host ships inside the desktop app), so its card says to install the Codync app there and open
it once, instead of *Install*.

A computer without the host shows *Install* on its card (production app only; there is no
released development host): two SSH commands from `main/ssh-command.ts`, the released
host into `~/.local/bin` (`packaging/install.sh --host-only`), then `codync-host install`
on the profile's port. On Linux that step also turns on linger without sudo when it can;
when it can't, the card shows the one `sudo loginctl enable-linger "$USER"` command. Once
the installed computer connects, the app asks whether to add it to the account when it is signed in
and the computer is in no account and not on a private relay (`CloudModel.joinAfterInstall`).

*Over SSH* also offers the `Host` entries of `~/.ssh/config` and the files it `Include`s
(`main/ssh-config.ts`, parser in `shared/ssh-config.ts`): named hosts only, not patterns, `Match`
blocks or git hosting aliases (user `git`), minus the ones already added. The app reads the file
only after the user chose *Allow* in that section; the answer (`sshConfigAccess` in the main
process prefs) is asked once, and after *Not now* a header button turns it on. Add opens the
editor with the alias as Host, so ssh still resolves user, port and keys from the config.
