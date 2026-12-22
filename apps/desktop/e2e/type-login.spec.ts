import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { createConnection } from 'node:net'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, sandbox, typeMessage } from './sandbox.ts'

// `type_login` (docs/features/computer-use.md#tools) types a saved login into the focused field, only where the login
// belongs, and the bot never sees the password. The host decides; on macOS Codync Screen reads the field and runs the
// driver that types, so its stand-in here says which field has the focus and notes what it is told to type.
test.skip(process.platform !== 'darwin', 'Only on macOS does Codync Screen read the focused field: elsewhere the host reads it itself.')

// A scripted agent: `TYPE <login> <field>` calls the computer server's type_login, and its reply is the answer.
const typingAgent = `import json,subprocess,sys
servers=[]
def send(m): sys.stdout.write(json.dumps({"jsonrpc":"2.0",**m})+"\\n"); sys.stdout.flush()
def type_login(login,field):
    s=next(s for s in servers if s["name"]=="computer")
    with subprocess.Popen([s["command"],*s["args"]],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf-8") as p:
        def rpc(i,method,params):
            p.stdin.write(json.dumps({"jsonrpc":"2.0","id":i,"method":method,"params":params})+"\\n"); p.stdin.flush()
            return json.loads(p.stdout.readline())["result"]
        rpc(0,"initialize",{"protocolVersion":"2025-06-18"})
        answer=rpc(1,"tools/call",{"name":"type_login","arguments":{"login":login,"field":field}})
        p.stdin.close()
        return ("Refused: " if answer.get("isError") else "Done: ")+answer["content"][0]["text"]
for line in sys.stdin:
    m=json.loads(line); method=m.get("method")
    if method=="initialize": send({"id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif method=="session/new":
        servers=m["params"]["mcpServers"]; send({"id":m["id"],"result":{"sessionId":"s1"}})
    elif method=="session/prompt":
        asked=next((l for l in m["params"]["prompt"][0]["text"].splitlines() if l.startswith("TYPE ")),None)
        text=type_login(*asked.split()[1:]) if asked else "ok"
        send({"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
        send({"id":m["id"],"result":{"stopReason":"end_turn"}})
`

/** The focused field as Codync Screen reads it: its app, the page it is in, and whether it is a password field. */
type Focus = { app: string; url?: string; secure: boolean }
type DriverCall = { name: string; arguments: { text: string } }

/** What every test saves as its login, and the process the focused field belongs to. */
const LOGIN = { username: 'e2e', password: 'e2e-not-a-secret' }
const PID = 4242

/** Connects as Codync Screen with both grants (protocol: host/crates/screen-protocol). `focus` is the field it reads,
 * `calls` what its driver was told to do. */
async function standInScreen() {
  const socket = createConnection(join(sandbox().home, 'screen.sock'))
  const send = (message: object) => socket.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`)
  const screen = { focus: undefined as Focus | undefined, calls: [] as DriverCall[], close: () => void socket.destroy() }
  const answer = (method: string, params: DriverCall) => {
    if (method === 'focusedField') return { pid: PID, ...screen.focus }
    if (method === 'driverTools') return { tools: [] }
    if (method !== 'driverCall') return {}
    screen.calls.push(params)
    // The driver may quote what it typed, which the bot must not hear.
    return { content: [{ type: 'text', text: `Typed ${params.arguments.text}` }] }
  }
  createInterface({ input: socket }).on('line', (line) => {
    const { id, method, params } = JSON.parse(line) as { id: number; method: string; params: DriverCall }
    send({ id, result: answer(method, params) })
  })
  await new Promise<void>((resolve, reject) => socket.once('connect', resolve).once('error', reject))
  send({ method: 'status', params: { platform: 'macos', capture: true, input: true } })
  return screen
}

type Field = keyof typeof LOGIN
type TypingBot = {
  /** Saves the login for `site`; its id. */
  save(site: string): Promise<string>
  /** Asks the bot for `field` of `login` while `focus` has the keyboard: it is typed into that app. */
  types(login: string, field: Field, focus: Focus): Promise<void>
  /** The same, refused with `why`: nothing is typed. */
  refuses(login: string, field: Field, focus: Focus, why: string): Promise<void>
}

/** Runs `run` with a bot that may use the computer, its chat open, and Codync Screen's stand-in connected. */
async function withTypingBot(run: (bot: TypingBot) => Promise<void>) {
  const { browser, page } = await attach()
  const screen = await standInScreen()
  const name = `Type login e2e ${Date.now()}`
  const script = test.info().outputPath('typing_agent.py')
  writeFileSync(script, typingAgent)
  const logins: string[] = []
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'updateBot', { id: bot.id, computer: true })
    await page.locator('.roster-row', { hasText: name }).click()
    const replies = page.locator('.transcript .message.agent')
    /** What the driver was told to do for the request, once the bot's reply `says` how it went. */
    const ask = async (login: string, field: Field, focus: Focus, says: string) => {
      screen.focus = focus
      screen.calls = []
      const before = await replies.count()
      await typeMessage(page, `TYPE ${login} ${field}`)
      await expect(replies).toHaveCount(before + 1, { timeout: 20_000 })
      await expect(replies.last()).toContainText(says)
      return screen.calls
    }
    await run({
      save: async (site) => {
        const { login } = await api<{ login: { id: string } }>(page, 'credentialSaveLogin', { site, ...LOGIN })
        logins.push(login.id)
        return login.id
      },
      types: async (login, field, focus) => {
        expect(await ask(login, field, focus, `Done: Typed the saved value into ${focus.app}.`))
          .toEqual([{ name: 'type_text', arguments: { pid: PID, text: LOGIN[field], session: `codync-${bot.id}` } }])
      },
      refuses: async (login, field, focus, why) => {
        expect(await ask(login, field, focus, `Refused: ${why}`)).toEqual([])
      },
    })
    const history = JSON.stringify(await api(page, 'history', { botId, limit: 100 }))
    expect(history, 'the bot never sees the password').not.toContain(LOGIN.password)
  } finally {
    screen.close()
    for (const id of logins) await api(page, 'credentialRemoveLogin', { id }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

/** A field of the page at `url`, in a browser. */
const inPage = (url: string, secure = true): Focus => ({ app: 'Google Chrome', url, secure })

test("a website's login is typed into a page of that site", () => withTypingBot(async (bot) => {
  const login = await bot.save('https://www.shop.example/login')
  await bot.types(login, 'username', inPage('https://shop.example/login', false))
  await bot.types(login, 'password', inPage('https://accounts.shop.example/login'))
}))

test("a website's login is refused in no page and in another site's, naming its site", () => withTypingBot(async (bot) => {
  const login = await bot.save('shop.example')
  await bot.refuses(login, 'password', { app: 'Google Chrome', secure: true },
    'The focused field is in Google Chrome, not in a page of shop.example. Open shop.example and click its sign-in field first.')
  await bot.refuses(login, 'password', inPage('https://shop.example.other.example/login'),
    'The focused field is in https://shop.example.other.example/login, not in a page of shop.example.')
}))

test('a login saved with a port is typed on that port and refused on another', () => withTypingBot(async (bot) => {
  const login = await bot.save('https://10.0.0.1:8006')
  await bot.types(login, 'password', inPage('https://10.0.0.1:8006/#v1:0'))
  await bot.refuses(login, 'password', inPage('https://10.0.0.1:8007/'),
    'The focused field is in https://10.0.0.1:8007/, not in a page of 10.0.0.1:8006.')
}))

test("an app's login is typed into the app of that name and refused in another", () => withTypingBot(async (bot) => {
  const login = await bot.save('Slack')
  await bot.types(login, 'password', { app: 'Slack', secure: true })
  await bot.refuses(login, 'password', { app: 'Notes', secure: true }, 'The focused field is in Notes, not in slack.')
}))

test('a password is refused outside a password field', () => withTypingBot(async (bot) => {
  const login = await bot.save('shop.example')
  await bot.refuses(login, 'password', inPage('https://shop.example/login', false), 'Click into the password field first')
}))
