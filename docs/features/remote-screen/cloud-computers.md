---
description: Read when changing the desktop a cloud computer shows, or what its first-boot setup does with the desktop the provider's image has.
---

# Cloud computers' desktops

A cloud computer's screen is a desktop of its own: Xvfb on `:20` (1920×1080) with an Xfce session, user units
`codync-display` and `codync-desktop` of the agents' user `codync-agent`, which the first-boot setup installs with
GStreamer (x264, libnice) and puts `DISPLAY=:20` in the host's service (`cloud/src/cloud-setup.ts`). The session runs
on that user's own bus, with the display in its user manager's environment, so the screen helper and the computer-use
driver read the apps' accessibility tree on the same accessibility bus as the apps. Phones, the
desktop app and bots all see that desktop. Computers made before this have no desktop until they are made again.

## The provider's own desktop

InstaBox's image has an Xvnc on `:1`, Boat's an Xorg on `:0` and boxd's an xpra on port 14500. They run as the provider's
user, which has passwordless sudo, so Codync never shows them or hands them to the agents. The setup
(`cloud/src/desktop-guard.ts`) keeps InstaBox's and boxd's for their own user:

- **The loopback ports** 14500 and 5900 to 5999 refuse the agents' user and the ids its user namespaces map to
  (`codync-desktop-guard`, iptables). They do so on every provider, so a bot that serves something
  on one of those ports can't open it there itself: it picks another port.
- **InstaBox's X server starts with a key**: `dpkg-divert` puts a small script in its place, which adds the key and lets in
  its user and root by name. The agents' user starts the same program without it.
- **A desktop that can't be kept so doesn't start** until the guard is up: boxd's has an `ExecCondition`, and InstaBox's
  script refuses. On an image without iptables the guard comes up once the desktop's packages are in; a boxd desktop
  closed for that opens again then.
- **An open InstaBox desktop is closed** when it runs without the key, which the setup log says: a server takes a key only
  when it starts. This matters for a machine the user adds, so the manual tells them to save their work first. A second
  setup leaves it open.

Checked on 2026-12-29 in a Debian 13 VM with Debian's TigerVNC, over a package reinstall and a reboot, and boxd's part there
with a stand-in service. Not yet run on InstaBox or boxd itself.
