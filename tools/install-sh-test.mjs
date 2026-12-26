// install.sh against a made-up release on disk: `node tools/install-sh-test.mjs`.
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

const script = join(dirname(fileURLToPath(import.meta.url)), '../packaging/install.sh')
const archive = `codync-host-${process.platform === 'darwin' ? 'macos' : 'linux'}-${process.arch === 'arm64' ? 'arm64' : 'x86_64'}`

/** Installs a host whose `codync-screen --check` does `check` (none: the archive has no helper). */
function install(check) {
  const dir = mkdtempSync(join(tmpdir(), 'codync-install-'))
  try {
    const release = join(dir, 'latest/download')
    const files = join(dir, archive)
    mkdirSync(release, { recursive: true })
    mkdirSync(files)
    writeFileSync(join(files, 'codync-host'), '#!/bin/sh\necho codync-host 9.9.9\n', { mode: 0o755 })
    if (check) writeFileSync(join(files, 'codync-screen'), `#!/bin/sh\n${check}\n`, { mode: 0o755 })
    const tarball = join(release, `${archive}.tar.gz`)
    execFileSync('tar', ['czf', tarball, '-C', dir, archive])
    writeFileSync(`${tarball}.sha256`, `${createHash('sha256').update(readFileSync(tarball)).digest('hex')}  ${archive}.tar.gz\n`)
    const bin = join(dir, 'bin')
    const env = { PATH: process.env.PATH, HOME: dir, CODYNC_BIN_DIR: bin, CODYNC_RELEASES_URL: `file://${dir}` }
    const run = spawnSync('sh', [script, '--host-only'], { env, encoding: 'utf8' })
    assert.equal(run.status, 0, run.stderr)
    assert.match(run.stdout, /Installed codync-host 9\.9\.9/)
    return { output: run.stdout, helper: existsSync(join(bin, 'codync-screen')) }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

const REMOTE_SCREEN = /Remote screen|screen from your phone/

test('the host installs without the screen helper, and with one that runs', () => {
  assert.doesNotMatch(install(null).output, REMOTE_SCREEN)
  const { output, helper } = install('exit 0')
  assert.doesNotMatch(output, REMOTE_SCREEN)
  assert.ok(helper)
})

test('an older helper that never answers the check does not hold the install', () => {
  const { output, helper } = install('exec sleep 60')
  assert.doesNotMatch(output, REMOTE_SCREEN)
  assert.ok(helper)
})

test('a helper that cannot run is said to be optional, with what it lacks', () => {
  const missing = install('echo gstreamer1.0-nice; echo a log line >&2; exit 1')
  assert.match(missing.output, /Optional: .* install gstreamer1\.0-nice\./)
  assert.ok(missing.helper, 'it runs once the package is there')
  assert.match(install('echo "error while loading shared libraries: libgstreamer-1.0.so.0" >&2; exit 127').output, /install GStreamer 1\.20 or newer\./)
  assert.match(install('echo "libc.so.6: version \\`GLIBC_2.34\' not found" >&2; exit 1').output, /won't run here: it needs Ubuntu 22\.04/)
})

/** Installs the Linux desktop app from a made-up AppImage (on any OS: `uname -s` says Linux), into a home that has `old` desktop entries. */
function installLinuxApp(old = []) {
  const dir = mkdtempSync(join(tmpdir(), 'codync-install-'))
  try {
    const arch = process.arch === 'arm64' ? 'arm64' : 'x86_64'
    const hostArchive = `codync-host-linux-${arch}`
    const release = join(dir, 'latest/download')
    mkdirSync(join(dir, hostArchive), { recursive: true })
    mkdirSync(release, { recursive: true })
    writeFileSync(join(dir, hostArchive, 'codync-host'), '#!/bin/sh\necho codync-host 9.9.9\n', { mode: 0o755 })
    const tarball = join(release, `${hostArchive}.tar.gz`)
    execFileSync('tar', ['czf', tarball, '-C', dir, hostArchive])
    // The AppImage runtime extracts the files matching a pattern into ./squashfs-root, as electron-builder lays them out.
    const appImage = join(release, `codync-linux-${arch}.AppImage`)
    writeFileSync(
      appImage,
      '#!/bin/sh\n[ "$1" = --appimage-extract ] || exit 1\nmkdir -p squashfs-root/usr/share/icons/hicolor/256x256/apps\necho png > squashfs-root/usr/share/icons/hicolor/256x256/apps/codync.png\n' +
        'printf "[Desktop Entry]\\nComment=Codync\\nComment[zh_TW]=隊友\\n" > squashfs-root/codync.desktop\n',
      { mode: 0o755 },
    )
    for (const file of [tarball, appImage]) {
      writeFileSync(`${file}.sha256`, `${createHash('sha256').update(readFileSync(file)).digest('hex')}  x\n`)
    }
    const shims = join(dir, 'shims')
    mkdirSync(shims)
    writeFileSync(join(shims, 'uname'), `#!/bin/sh\n[ "$1" = -s ] && { echo Linux; exit 0; }\nexec ${execFileSync('sh', ['-c', 'command -v uname'], { encoding: 'utf8' }).trim()} "$@"\n`, { mode: 0o755 })
    const data = join(dir, 'data')
    mkdirSync(join(data, 'applications'), { recursive: true })
    for (const name of old) writeFileSync(join(data, 'applications', name), '[Desktop Entry]\n')
    const env = { PATH: `${shims}:${process.env.PATH}`, HOME: dir, XDG_DATA_HOME: data, CODYNC_BIN_DIR: join(dir, 'bin'), CODYNC_RELEASES_URL: `file://${dir}` }
    const run = spawnSync('sh', [script, '--app'], { env, encoding: 'utf8' })
    assert.equal(run.status, 0, run.stderr)
    const entries = readdirSync(join(data, 'applications'))
    const icon = join(data, 'icons/hicolor/256x256/apps/codync.png')
    return { entries, entry: entries.length === 1 ? readFileSync(join(data, 'applications', entries[0]), 'utf8') : '', icon: existsSync(icon) }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

test('the Linux launcher is named after the app ID Electron gives its windows, with the app icon', () => {
  // Electron names the window's Wayland app ID after package.json's desktopName, else after the app's name: codync.
  assert.equal(JSON.parse(readFileSync(join(dirname(script), '../apps/desktop/package.json'), 'utf8')).desktopName, undefined)
  const { entries, entry, icon } = installLinuxApp(['com.pokai.Codync.desktop'])
  assert.deepEqual(entries, ['codync.desktop'], 'an entry under another name is a second app in the Dock')
  assert.match(entry, /^Icon=codync$/m)
  assert.ok(icon, 'the icon the entry names is installed from the AppImage')
  assert.deepEqual(entry.match(/^Comment.*$/gm), ['Comment=Your coding agents as teammates', 'Comment[zh_TW]=隊友'], 'the line under the name in every language the AppImage has')
})
