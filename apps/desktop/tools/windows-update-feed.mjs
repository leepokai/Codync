// Windows architectures share latest.yml; electron-updater selects the matching file by its name.
import { readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { buildBlockMap } from 'app-builder-lib/out/targets/blockmap/blockmap.js'
import { parse, stringify } from 'yaml'

export function mergeWindowsUpdateFeeds(x64, arm64) {
  if (!x64.version || x64.version !== arm64.version) throw new Error('Windows update feed versions must match')
  for (const [arch, feed] of [['x64', x64], ['arm64', arm64]]) {
    const expected = `codync-windows-${arch}.exe`
    if (feed.files?.length !== 1 || feed.files[0].url !== expected || !feed.files[0].sha512) {
      throw new Error(`Windows ${arch} update feed must describe ${expected} with its SHA-512`)
    }
  }
  // Keep x64 path/sha512 for legacy clients that predate the files array.
  return { ...x64, files: [...x64.files, ...arm64.files] }
}

// Signing rewrites the installer's bytes, so its feed entry takes the signed file's SHA-512 and size.
export function withInstallerHash(feed, { sha512, size }) {
  const files = feed.files.map((file) => ({ ...file, sha512, size }))
  return { ...feed, files, ...(feed.sha512 && { sha512 }) }
}

// Rebuilds <installer>.blockmap the way electron-builder does (gzip) and returns the file's SHA-512 and size.
export async function rehashInstaller(installer) {
  const { sha512, size } = await buildBlockMap(installer, 'gzip', `${installer}.blockmap`)
  return { sha512, size }
}

async function main([x64Path, arm64Path, output, signedDir]) {
  if (!x64Path || !arm64Path || !output) {
    throw new Error('usage: windows-update-feed.mjs <x64.yml> <arm64.yml> <output.yml> [<dir of signed installers>]')
  }
  let x64 = parse(readFileSync(x64Path, 'utf8'))
  let arm64 = parse(readFileSync(arm64Path, 'utf8'))
  if (signedDir) {
    x64 = withInstallerHash(x64, await rehashInstaller(join(signedDir, 'codync-windows-x64.exe')))
    arm64 = withInstallerHash(arm64, await rehashInstaller(join(signedDir, 'codync-windows-arm64.exe')))
  }
  writeFileSync(output, stringify(mergeWindowsUpdateFeeds(x64, arm64)))
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error)
    process.exit(1)
  })
}
