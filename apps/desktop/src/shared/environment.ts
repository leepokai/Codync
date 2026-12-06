/** Installed identities. Production values stay unchanged when adding Codync Dev. */
export function environmentProfile(environment: 'main' | 'dev') {
  const dev = environment === 'dev'
  return {
    environment,
    name: dev ? 'Codync Dev' : 'Codync',
    appId: dev ? 'com.pokai.Codync.dev' : 'com.pokai.Codync',
    scheme: dev ? 'codync-dev' : 'codync',
    dataFolder: dev ? '.codync-dev' : '.codync',
    port: dev ? 19223 : 19222,
    hostLabel: dev ? 'com.pokai.codync.dev.host' : 'com.pokai.codync.host',
    systemdUnit: dev ? 'codync-dev-host.service' : 'codync-host.service',
    windowsService: dev ? 'CodyncDevHost' : 'CodyncHost',
    supervisor: dev ? 'codync-dev-hostw.exe' : 'codync-hostw.exe',
    screenLabel: dev ? 'com.pokai.Codync.dev.screen' : 'com.pokai.Codync.screen',
    screenName: dev ? 'CodyncDevScreen' : 'CodyncScreen',
    releaseUpdates: !dev,
  }
}

/** `CODYNC_CLIENT_ONLY=1` (or `true`, `yes`): this app runs no host and manages none. */
export function clientOnlyFrom(value: string | undefined): boolean {
  return /^(1|true|yes)$/i.test(value ?? '')
}

/**
 * Whether a service action (install, stop, uninstall) may touch the host daemon. A client-only app starts none, so
 * the daemon it would reach is another copy's — its build names one service, not one per data folder.
 */
export function mayManageHostService(host: { devPort: number | null; clientOnly: boolean }): boolean {
  return host.devPort === null && !host.clientOnly
}

/** Refuse to manage a different environment's daemon, including pre-isolation dev hosts. */
export function hostEnvironmentError(expected: 'main' | 'dev', actual?: string): string | null {
  if (actual === expected || (expected === 'main' && actual === undefined)) return null
  return `This ${expected === 'dev' ? 'Codync Dev' : 'Codync'} app found a host from ${actual ?? 'an unidentified environment'}. Start the matching host on its own port.`
}
