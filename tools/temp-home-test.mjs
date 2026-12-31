// Self-check for temp-home.mjs: node tools/temp-home-test.mjs
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readdirSync, rmSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join } from 'node:path'
import { furnish, tempBase, testEnv } from './temp-home.mjs'

const env = testEnv({ PATH: '/bin', XDG_CONFIG_HOME: '/Users/me/.config', XDG_CACHE_HOME: '/var/cache/x' }, '/tmp/h', '/Users/me', 'darwin')
assert.equal(env.HOME, '/tmp/h')
assert.equal(env.CODYNC_TEST_HOME, '/tmp/h')
assert.equal(env.CARGO_HOME, '/Users/me/.cargo')
assert.equal(env.RUSTUP_HOME, '/Users/me/.rustup')
assert.equal(env.XDG_CONFIG_HOME, undefined, 'an XDG folder inside the real home is dropped')
assert.equal(env.XDG_CACHE_HOME, '/var/cache/x', 'one outside it stays')
assert.equal(env.USERPROFILE, undefined)
assert.equal(testEnv({ CARGO_HOME: '/opt/cargo' }, '/tmp/h', '/Users/me', 'win32').USERPROFILE, '/tmp/h')
assert.equal(testEnv({ CARGO_HOME: '/opt/cargo' }, '/tmp/h', '/Users/me').CARGO_HOME, '/opt/cargo')

// A bot's shell names its host's real data folder: no test process gets it.
const bot = testEnv(
  { CODYNC_HOME: '/Users/me/.codync-dev', CODYNC_BOT: 'b', CODYNC_AGENT_ACCOUNT: 'a', CLAUDE_CONFIG_DIR: '/Users/me/.c', CODYNC_TEST_BUBBLEWRAP: '1' },
  '/tmp/h',
  '/Users/me',
)
assert.equal(bot.CODYNC_HOME, undefined)
assert.equal(bot.CODYNC_BOT, undefined)
assert.equal(bot.CODYNC_AGENT_ACCOUNT, undefined, 'a bot shell\'s agent login stays out of the tests')
assert.equal(bot.CLAUDE_CONFIG_DIR, undefined)
assert.equal(bot.CODYNC_TEST_BUBBLEWRAP, '1', "a test's own switch stays")

// Windows keeps its temporary folder in the profile, so the home goes to the system drive instead.
assert.equal(tempBase('C:\\Users\\me\\AppData\\Local\\Temp', 'C:\\Users\\me', 'win32', { SystemDrive: 'D:' }), 'D:\\codync-test-homes')
assert.equal(tempBase('c:\\users\\ME\\AppData\\Local\\Temp', 'C:\\Users\\me', 'win32', {}), 'C:\\codync-test-homes')
assert.equal(tempBase('D:\\a\\_temp', 'C:\\Users\\me', 'win32', {}), 'D:\\a\\_temp')
assert.equal(tempBase('/var/folders/x/T', '/Users/me', 'darwin'), '/var/folders/x/T')

// A Windows home has the folder Chrome makes its sandbox's profile in; the others start empty.
const bareHome = mkdtempSync(join(tmpdir(), 'codync-furnish-'))
furnish(bareHome, 'darwin')
assert.deepEqual(readdirSync(bareHome), [])
furnish(bareHome, 'win32')
assert.equal(existsSync(join(bareHome, 'AppData', 'Local')), true)
rmSync(bareHome, { recursive: true })

// End to end: the command sees a new, empty home that isn't the real one, the guard passes there, and the folder goes.
const node = process.execPath
const seen = spawnSync(node, ['tools/temp-home.mjs', node, '--import', './tools/temp-home-guard.mjs', '-e',
  'const os=require("node:os");const fs=require("node:fs");console.log(JSON.stringify({home:os.homedir(),files:fs.readdirSync(os.homedir())}))'], { encoding: 'utf8' })
assert.equal(seen.status, 0, seen.stderr)
const { home, files } = JSON.parse(seen.stdout)
assert.notEqual(home, homedir())
assert.deepEqual(files, process.platform === 'win32' ? ['AppData'] : [])
assert.equal(existsSync(home), false, 'the temporary home is deleted afterwards')

// Without the wrapper the guard stops the process loudly.
const bare = spawnSync(node, ['--import', './tools/temp-home-guard.mjs', '-e', 'console.log("ran")'], { encoding: 'utf8', env: { ...process.env, CODYNC_TEST_HOME: '' } })
assert.equal(bare.status, 1)
assert.match(bare.stderr, /must not run in the real home/)
assert.doesNotMatch(bare.stdout, /ran/)
console.log('temp-home: ok')
