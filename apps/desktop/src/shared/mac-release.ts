export const macPublicKey = 'Ya7NuToAc9AL2Y6sLt2zXDUgL8J_UYuH7b6Q90ieArw'
export const macOrigin = 'https://dev-releases.codync.dev'
export const macTip = 'macos/latest.json'
export const macFiles = ['Codync-Dev.dmg', 'Codync-Dev.zip', 'Codync-Dev.dmg.sha256', 'Codync-Dev.zip.sha256']
export const macPrefix = (version: string) => `macos/builds/${version}/`
export const isMacBuild = (v: unknown): v is string =>
  typeof v === 'string' && /^(?:0|[1-9]\d{0,7})(?:\.(?:0|[1-9]\d{0,7})){2}-dev\.[1-9]\d{0,13}\.[1-9]\d{0,5}$/.test(v)

export interface MacRelease {
  channel: 'codync-dev-macos'
  version: string
  previous: string[]
  sha512: string
  dmgSha256: string
  size: number
  releaseDate: string
}

const decode = (s: string) => Uint8Array.from(atob(s), c => c.charCodeAt(0))

/** Only signed build identifiers, never a server-supplied download URL or deletion prefix. */
export async function readMacRelease(raw: string): Promise<MacRelease> {
  const { payload, signature } = JSON.parse(raw)
  const key = await crypto.subtle.importKey('raw', decode(macPublicKey.replaceAll('-', '+').replaceAll('_', '/')), 'Ed25519', false, ['verify'])
  if (typeof payload !== 'string' || !await crypto.subtle.verify('Ed25519', key, decode(signature), new TextEncoder().encode(payload))) {
    throw new Error('Invalid Dev Mac release signature')
  }
  const data: MacRelease = JSON.parse(payload)
  if (data.channel !== 'codync-dev-macos' || !isMacBuild(data.version)
    || !Array.isArray(data.previous) || data.previous.length > 2 || !data.previous.every(isMacBuild)
    || new Set([data.version, ...data.previous]).size !== data.previous.length + 1
    || !Number.isSafeInteger(data.size) || data.size <= 0 || !/^[a-f0-9]{64}$/.test(data.dmgSha256)
    || !/^[A-Za-z0-9+/]{86}==$/.test(data.sha512) || !Number.isFinite(Date.parse(data.releaseDate))) {
    throw new Error('Invalid Dev Mac release metadata')
  }
  return data
}

/** The workflow run id and its attempt increase even between app version bumps. */
export function compareMacBuilds(left: string, right: string): number {
  const parts = (v: string) => v.split('.').map(n => Number.parseInt(n, 10))
  const a = parts(left)
  const b = parts(right)
  for (const i of [0, 1, 2, 3, 4]) {
    if (a[i] !== b[i]) return a[i]! - b[i]!
  }
  return 0
}
