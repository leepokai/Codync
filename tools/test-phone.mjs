// What a worktree sandbox's two test phones share (docs/guides/dev-app.md#worktree-sandboxes): the iPhone simulator
// (ios-simulator.mjs) and the Android emulator (android-emulator.mjs) take the same commands and print the same things.
// Each describes itself as a `phone`:
//   kind, script, prefix              what it is called, the tool that runs it, what its device names start with
//   problem()                         why this computer can't run it, else null
//   refusal()                         why it isn't started here though it could be, else null (Android: CI runs it)
//   exists(device), serialOf(device)  whether it was made; its adb serial or udid while it runs, else null
//   start(device, { window })         boots it, made first when missing, and returns its serial once it has booted
//                                     (the iPhone's also takes what its iOS runs with: startSimulator; the emulator's
//                                     `minutes`, how long it stays up)
//   stop(device), remove(device)      false when there was nothing to stop or delete
// The iPhone's, shut down once nobody uses it (open-simulators.mjs), has more:
//   reopens(device)                   its udid whether it runs or not, when whoever needs it may open it again, else null
//   deviceOf(udid)                    the name of the one with this udid
//   settled(device), used(udid, device, tested)  before it is asked something: waits for a shutdown that has begun and says
//                                     why it isn't running; after: notes that it was used until now, `tested` by a flow run
// A `device` is the phone's own name for a sandbox's: the prefix, then the sandbox's name.
import { realpathSync } from 'node:fs'
import { basename, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { sandboxName } from '../apps/desktop/src/shared/dev-sandbox.ts'

/** Whether `device` is a sandbox's: the phone's prefix, then one plain word (no separator, no `..`: an AVD's name is
 * its files' too). Any other device is someone's own. */
export function isOurs({ prefix }, device) {
  return device.startsWith(prefix) && /^[A-Za-z0-9._-]+$/.test(device.slice(prefix.length)) && !device.includes('..')
}

export function mustBeOurs(phone, device) {
  if (!isOurs(phone, device)) throw new Error(`${device} isn't a worktree ${phone.kind} (${phone.prefix}<name>).`)
}

/** Boots the phone when it is this computer's turn, and an iPhone simulator when one more may be open: a boot is heavy, a phone that runs already isn't. */
export async function boot(phone, device, options) {
  const shutDown = await phone.settled?.(device)
  if (phone.serialOf(device)) return phone.start(device, options)
  // Before its turn: what won't start needn't wait to be told so.
  const refusal = phone.refusal()
  if (refusal) throw new Error(refusal)
  // Only here, for no other command needs the queue's database.
  const { takeHeavyTurn } = await import('./work-queue.mjs')
  const turn = await takeHeavyTurn(`the boot of ${device}`, { phones: phone.reopens ? [phone.reopens(device) ?? device] : [] })
  if (shutDown) console.error(`${shutDown.why} Opening it again.`)
  try {
    return await phone.start(device, options)
  } finally {
    turn.leave()
  }
}

/** The serial of a running phone, whoever asks being about to use it; '' when it isn't running, which stderr then explains. */
async function serial(phone, device) {
  const shutDown = await phone.settled?.(device)
  const running = phone.serialOf(device)
  if (running) phone.used?.(running, device)
  else if (shutDown) console.error(`${shutDown.why} ${shutDown.how}`)
  return running ?? ''
}

async function answer(phone, command, device, options) {
  switch (command) {
    case 'start': return boot(phone, device, options)
    case 'serial': return serial(phone, device)
    case 'stop': return await phone.stop(device) ? `stopped ${device}` : `${device} isn't running`
    case 'delete': return await phone.remove(device) ? `deleted ${device}` : `no ${device}`
    default: throw new Error(`Usage: node ${phone.script} start|serial|stop|delete [sandbox name] [--window]${phone.usage ?? ''}`)
  }
}

/** `--minutes=<n>` among the arguments, as a number above 0; none without it. */
function minutesIn(args) {
  const given = args.find((a) => a.startsWith('--minutes='))?.slice('--minutes='.length)
  if (given !== undefined && !(Number(given) > 0)) throw new Error(`--minutes is a number above 0, not ${given}.`)
  return given === undefined ? {} : { minutes: Number(given) }
}

/** The command line of the phone's tool (`url` is its module): the named sandbox's device, by default this worktree's. */
export async function phoneCommand(phone, url) {
  if (!process.argv[1] || realpathSync(process.argv[1]) !== fileURLToPath(url)) return
  const args = process.argv.slice(2)
  const [command, sandbox = sandboxName(basename(resolve(import.meta.dirname, '..')))] = args.filter((a) => !a.startsWith('--'))
  try {
    const problem = phone.problem()
    if (problem) throw new Error(problem)
    console.log(await answer(phone, command, phone.prefix + sandbox, { window: args.includes('--window'), ...minutesIn(args) }))
  } catch (e) {
    console.error(e.message)
    process.exit(1)
  }
}
