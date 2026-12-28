// Some providers' images have a desktop of their own that their console opens (boxd's xpra session, InstaBox's VNC
// desktop). It belongs to the provider's user: these setup lines keep it for that user, and Codync's agents get their
// own (`desktopLines` in `cloud-setup.ts`). A desktop that can't be kept so doesn't start.

import { writeFile } from "./setup-file";

/** The loopback ports those desktops listen on: boxd's xpra, and VNC's displays. */
const PORTS = "14500,5900:5999";
const GUARD = "codync-desktop-guard";
/** The user ids user namespaces map to: no account or service of the machine has one. */
const MAPPED_UIDS = "65536-4294967294";

const guardUnit = (agent: string) => [
  "[Unit]",
  "Description=Keeps the desktop of the provider for its own user",
  `Before=${BOXD}`,
  "[Service]",
  "Type=oneshot",
  "RemainAfterExit=yes",
  ...["iptables", "ip6tables"].flatMap((t) =>
    [agent, MAPPED_UIDS].map((who) => `ExecStart=/usr/sbin/${t} -w -I OUTPUT -o lo -p tcp -m multiport --dports ${PORTS} -m owner --uid-owner ${who} -j REJECT`),
  ),
  "[Install]",
  "WantedBy=multi-user.target",
];

/** boxd's desktop, which its console starts when the owner opens it: only while the guard is up. */
const BOXD = "boxd-desktop.service";

/** The key file the VNC desktop's X server starts with: with one loaded, the server lets in only who has the key. The
 * provider's user has it in its own `~/.Xauthority`; once the server is up, it lets in that user and root by name too,
 * whatever their environment is. */
const KEY_DIR = "/etc/codync-desktop";
const KEY = `${KEY_DIR}/Xauthority`;
/** The key file's one entry, for display `:1` of any host, up to its 16 random bytes. InstaBox's desktop always runs on
 * that display (its SDK's `DESKTOP_DISPLAY`). */
const KEY_ENTRY = "\\377\\377\\000\\000\\000\\0011\\000\\022MIT-MAGIC-COOKIE-1\\000\\020";
/** The name a diverted X server keeps. */
const REAL = ".codync-real";

/** Stands in for the VNC desktop's X server: the server itself, only while the guard is up, always with the key. The
 * agents' own user starts it as it likes. */
const xvncWrapper = (agent: string) => [
  "#!/bin/sh",
  // Started as `Xvnc`, a link to it.
  `R="$(readlink -f "$0")${REAL}"`,
  `[ "$(id -un)" != ${agent} ] || exec "$R" "$@"`,
  `if ! systemctl -q is-active ${GUARD} || ! [ -r ${KEY} ] || ! [ -s ${KEY} ]; then echo "Codync: this desktop stays off, since it can not be kept for its own user" >&2; exit 1; fi`,
  // Not the server's own child: it never collects one, and a leftover by the name `Xvnc` looks like a server without the
  // key to the next setup.
  `(for _ in $(seq 50); do XAUTHORITY=${KEY} DISPLAY=:1 xhost +si:localuser:root "+si:localuser:$(id -un)" && break; sleep 0.2; done </dev/null >/dev/null 2>&1 &)`,
  'for a; do shift; [ "$a" = -ac ] || set -- "$@" "$a"; done',
  `exec "$R" "$@" -auth ${KEY}`,
];

/** What the guard needs that an image may lack; installed with the desktop's packages, then `desktopGuardStart`. */
export const DESKTOP_GUARD_PACKAGES = ["iptables", "x11-xserver-utils"];
/** Opens boxd's desktop again too when `desktopGuardLines` closed it (`BOXD_OPEN`). */
export const desktopGuardStart = `if sudo -n systemctl start ${GUARD} && [ -n "$BOXD_OPEN" ]; then sudo -n systemctl start ${BOXD} || true; fi`;

/** Run as the provider's user, once the user `agent` exists and before anything runs as it. */
export function desktopGuardLines(agent: string): string[] {
  return [
    writeFile(`/etc/systemd/system/${GUARD}.service`, guardUnit(agent)),
    `if systemctl cat ${BOXD} >/dev/null 2>&1; then`,
    `  sudo -n install -d -m 0755 /etc/systemd/system/${BOXD}.d`,
    `  ${writeFile(`/etc/systemd/system/${BOXD}.d/codync.conf`, ["[Service]", `ExecCondition=/usr/bin/systemctl -q is-active ${GUARD}`])}`,
    "fi",
    "sudo -n systemctl daemon-reload",
    `sudo -n systemctl enable ${GUARD} || true`,
    // One that is just starting counts as open too.
    "BOXD_OPEN=",
    `if ! sudo -n systemctl restart ${GUARD} && ! systemctl show -P ActiveState ${BOXD} | grep -qx "inactive\\|failed"; then BOXD_OPEN=1; sudo -n systemctl stop ${BOXD}; echo "Codync: closed the provider's desktop until it can be kept for its own user" >&2; fi`,
    // The VNC server is Debian's, or where the image put its own; diverted, it stays wrapped when its package updates
    // or comes later. Where the path has another diversion, the server is moved by hand, never overwritten.
    "if command -v dpkg-divert >/dev/null; then",
    `  sudo -n install -d -m 0755 ${KEY_DIR}`,
    `  if ! sudo -n test -s ${KEY}; then`,
    `    { printf "${KEY_ENTRY}"; head -c 16 /dev/urandom; } | sudo -n install -o root -g "$(id -gn)" -m 0640 /dev/stdin ${KEY}`,
    // First, so an older key for that display doesn't come before it.
    `    (umask 077; { cat ${KEY}; cat "$HOME/.Xauthority" 2>/dev/null || true; } > "$HOME/.Xauthority.codync"; mv "$HOME/.Xauthority.codync" "$HOME/.Xauthority")`,
    "  fi",
    '  X="$(readlink -f "$(command -v Xvnc || echo /usr/bin/Xtigervnc)")"',
    `  sudo -n dpkg-divert --local --rename --divert "$X${REAL}" --add "$X" >/dev/null || ! [ -e "$X" ] || [ -e "$X${REAL}" ] || sudo -n mv "$X" "$X${REAL}"`,
    `  ${writeFile('"$X"', xvncWrapper(agent))}`,
    '  sudo -n chmod 0755 "$X"',
    // One that runs already would go on without the key; its console starts it again. One with the key runs under the
    // diverted name, which this doesn't match, so a second setup leaves it open.
    '  if sudo -n pkill -x "Xvnc|Xtigervnc"; then echo "Codync: closed the provider\'s desktop, so it starts again with a key; open it from the provider\'s console" >&2; fi',
    "fi",
  ];
}
