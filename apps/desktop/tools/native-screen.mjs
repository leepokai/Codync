// Builds Codync Screen (Remote screen capture and input) into build/native/CodyncScreen.app for the
// Mac app to bundle, unsigned (electron-builder signs it; the cua-driver the Xcode target embeds
// keeps its own signature). Without it the app registers a launch agent pointing at a missing
// helper and Remote screen never starts.
import { execFileSync } from 'node:child_process'
import { cpSync, mkdirSync, rmSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

if (process.platform !== 'darwin') process.exit(0)
const env = process.argv[2] ?? 'main'
if (!['main', 'dev'].includes(env)) throw new Error(`unknown environment ${env}`)
// tools/install-dev.sh has just built it, and the iPhone app now builds in build/dd, which takes one build at a time.
if (env === 'dev' && process.env.CODYNC_SCREEN_BUILT) process.exit(0)
const name = env === 'dev' ? 'CodyncDevScreen' : 'CodyncScreen'
const configuration = env === 'dev' ? 'DevRelease' : 'Release'
const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const repo = join(root, '../..')
const derived = join(repo, 'build/dd')
// The release build (`main`, run by release CI) stays on plain xcodebuild so the shipped helper keeps
// its real paths; dev builds share the compile cache: docs/guides/xcode-build-cache.md.
const xcodebuild = env === 'dev' ? join(repo, 'tools/xcodebuild.sh') : 'xcodebuild'
execFileSync(xcodebuild, [
  'build', '-project', join(repo, 'apps/Codync.xcodeproj'), '-scheme', env === 'dev' ? 'Screen Dev' : 'Screen', '-configuration', configuration,
  '-destination', 'generic/platform=macOS', '-derivedDataPath', derived, '-quiet',
  'CODE_SIGN_IDENTITY=-', 'CODE_SIGNING_REQUIRED=NO', 'CODE_SIGNING_ALLOWED=NO',
], { stdio: 'inherit' })
const out = join(root, `build/native/${name}.app`)
mkdirSync(dirname(out), { recursive: true })
rmSync(out, { recursive: true, force: true })
cpSync(join(derived, `Build/Products/${configuration}/${name}.app`), out, { recursive: true, verbatimSymlinks: true })
console.log('screen: built')
