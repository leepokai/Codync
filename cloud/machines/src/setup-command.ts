// The one shell script a provider that takes nothing at create (InstaBox, E2B, boxd) runs on a new machine once it runs.

import type { Setup } from "./types";

const base64 = (text: string) => btoa(Array.from(new TextEncoder().encode(text), (b) => String.fromCharCode(b)).join(""));

/** A script for `bash -s` as the guest user: writes the files (private) under its home, then starts the setup script
 * detached, so the exec returns at once and the setup outlives it (its output in `~/.codync-setup.log`). */
export function setupCommand(setup: Setup): string {
  const lines = ["set -eu", "umask 077", "cd ~"];
  for (const f of setup.files) {
    const dir = f.path.includes("/") ? f.path.slice(0, f.path.lastIndexOf("/")) : ".";
    lines.push(`mkdir -p '${dir}'`, `printf %s '${base64(f.content)}' | base64 -d > '${f.path}'`);
  }
  lines.push(
    `printf %s '${base64(setup.setupScript)}' | base64 -d > .codync-setup.sh`,
    "setsid nohup bash .codync-setup.sh > .codync-setup.log 2>&1 < /dev/null &",
  );
  return `${lines.join("\n")}\n`;
}
