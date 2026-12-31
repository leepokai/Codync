// A worktree sandbox's two test phones, found, stopped and deleted here the same way by all that handle a sandbox:
// `npm run dev` (its hints and `--prune`), `npm run phone-account`, stop-port.mjs and maestro-run.mjs.
import { androidEmulator } from './android-emulator.mjs'
import { iosSimulator } from './ios-simulator.mjs'
import { boot, isOurs } from './test-phone.mjs'

/** By the platform's name, as a flow's `when: platform` and `phone-account --ios` say it. */
export const phones = { ios: iosSimulator, android: androidEmulator }

/** The phone a flow run takes when none is named: the one this computer can run. */
export const usualPhone = process.platform === 'darwin' ? 'ios' : 'android'

/** The phones this computer can run: no iPhone without a Mac and Xcode. */
export const phonesHere = () => Object.values(phones).filter((phone) => !phone.problem())

/** The serial of the sandbox's phone; throws the command that boots it when it isn't running. */
export function runningSerial(phone, sandbox) {
  const problem = phone.problem()
  if (problem) throw new Error(problem)
  const device = phone.prefix + sandbox
  const serial = phone.serialOf(device)
  if (!serial) throw new Error(phone.refusal() ?? `No running ${phone.kind} "${device}": \`node ${phone.script} start ${sandbox}\` boots it (docs/guides/dev-app.md#worktree-sandboxes).`)
  return serial
}

/** The serial of the sandbox's phone, running or shut down until whoever needs it opens it again (the iPhone's); else throws as `runningSerial`. */
export function serialToOpen(phone, sandbox) {
  const serial = phone.problem() ? null : phone.reopens?.(phone.prefix + sandbox)
  return serial ?? runningSerial(phone, sandbox)
}

/** The serial of the sandbox's phone, opened again first when it was shut down. */
export async function openSerial(phone, sandbox) {
  const serial = serialToOpen(phone, sandbox)
  return phone.reopens ? boot(phone, phone.prefix + sandbox) : serial
}

/** The sandbox's phone once it runs (its name and serial), else the command that boots it, which makes it first when missing. */
export function phoneHint(phone, sandbox) {
  const device = phone.prefix + sandbox
  const start = `node ${phone.script} start ${sandbox}`
  try {
    const serial = phone.serialOf(device)
    if (serial) return `"${device}" ${serial}`
    if (phone.refusal()) return 'runs in the cloud: node tools/cloud-tests.mjs  (docs/guides/test-stack/in-the-cloud.md)'
    return phone.exists(device) ? start : `${start}  (makes "${device}" first)`
  } catch (e) {
    return `${start}  (${e.message})`
  }
}

/** Has each of the sandbox's phones do `action`, the others too when one fails, and says which had something to do; then throws what failed. */
async function each(sandbox, action, done) {
  const failed = []
  for (const phone of phonesHere()) {
    const device = phone.prefix + sandbox
    // No phone can have this name, so there is none.
    if (!isOurs(phone, device)) continue
    try {
      if (await phone[action](device)) console.log(`${done} ${phone.kind} ${device}`)
    } catch (e) {
      failed.push(e.message)
    }
  }
  if (failed.length) throw new Error(failed.join('\n'))
}

/** Stops the sandbox's running phones; they keep their apps and data. */
export const stopPhones = (sandbox) => each(sandbox, 'stop', 'Stopped')

/** Deletes the sandbox's phones, stopped first. */
export const deletePhones = (sandbox) => each(sandbox, 'remove', 'Deleted')
