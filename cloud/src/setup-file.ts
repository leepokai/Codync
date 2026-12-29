/** A setup script's line that writes `lines` to `path` as root, or as user `as`: each line is its own `printf`
 * argument, never its format. Every line is fixed, a checked setting (`VAR` in `cloud-setup.ts`) or the checked release
 * channel (`CHANNEL` in `host-releases.ts`), so none holds a `'`. */
export const writeFile = (path: string, lines: string[], as?: string) =>
  `printf '%s\\n' ${lines.map((l) => `'${l}'`).join(" ")} | sudo -n ${as ? `-u ${as} ` : ""}tee ${path} >/dev/null`;
