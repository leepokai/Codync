import assert from 'node:assert/strict'
import { test } from 'node:test'
import { loginProfileChoices, draftOf, groupMemberCount, isChat, isReplyable, isSharedSpace, normalizeBot, remoteMemberAsBot, botStatus, quoteOf, voiceNoteOf, type Backend, type Entry, type SharedFile } from './models.ts'
import { remoteBotGroups, remoteBotsForGroup, type NetworkView } from './network.ts'

test('a bot keeps its login profile through the settings draft, and picks among the signed-in ones', () => {
  assert.equal(draftOf(normalizeBot({ id: 'b', backend: 'claude', loginProfile: 'a2' })).loginProfile, 'a2')
  assert.equal(draftOf(normalizeBot({ id: 'b', backend: 'claude' })).loginProfile, null, 'sent as null, so the host clears it')
  const loginProfiles = [{ id: 'a1', kind: 'account' as const, name: 'ada@example.com', signedIn: true }, { id: 'a2', kind: 'apiKey' as const, name: null, signedIn: false }]
  const claude = { id: 'claude', loginProfiles } as Backend
  assert.deepEqual(loginProfileChoices(claude, null).map((a) => a.id), ['a1'])
  assert.deepEqual(loginProfileChoices(claude, 'a2').map((a) => a.id), ['a1', 'a2'], 'its own stays listed')
  assert.deepEqual(loginProfileChoices({ id: 'gemini' } as Backend, null), [])
})

test('a bot keeps its Fast mode through the settings draft', () => {
  const bot = normalizeBot({ id: 'b', backend: 'codex', fastMode: true })
  assert.equal(bot.fastMode, true)
  assert.equal(draftOf(bot).fastMode, true)
})

test('remembering the person is the host\'s word, else the switch from an older host', () => {
  assert.equal(normalizeBot({ id: 'b', rememberPerson: true, rememberingPerson: false }).rememberingPerson, false)
  assert.equal(normalizeBot({ id: 'b', rememberPerson: false }).rememberingPerson, false, 'an older host: the switch')
  assert.equal(normalizeBot({ id: 'b' }).rememberingPerson, true)
})

test('a bot without a section, or with a cleared one, has none', () => {
  assert.equal(normalizeBot({ id: 'b', section: 'Work' }).section, 'Work')
  assert.equal(normalizeBot({ id: 'b' }).section, undefined)
  assert.equal(normalizeBot({ id: 'b', section: '' }).section, undefined)
})

test('a host without Fast mode reads as off', () => {
  assert.equal(normalizeBot({ id: 'b' }).fastMode, false)
})

test('the chat offers Fast mode until the agent says it has none, and while it is on', async () => {
  const { fastModeShown, fastModeState, fastModeRefusal } = await import('./fast-mode.ts')
  assert.equal(fastModeShown(normalizeBot({ id: 'b' })), true)
  assert.equal(fastModeShown(normalizeBot({ id: 'b', fastModeSupport: 'unsupported' })), false)
  assert.equal(fastModeShown(normalizeBot({ id: 'b', fastModeSupport: 'offered' })), true)
  assert.equal(fastModeShown(normalizeBot({ id: 'b', fastMode: true, fastModeSupport: 'unsupported' })), true)
  assert.equal(fastModeShown(normalizeBot({ id: 'g', kind: 'group', fastModeSupport: 'offered' })), false)
  const refused = normalizeBot({ id: 'b', fastMode: true, fastModeSupport: 'refused', fastModeIssue: 'requires extra usage' })
  assert.equal(fastModeState(refused), 'refused')
  assert.match(fastModeRefusal(refused) ?? '', /requires extra usage/)
})


test('memory lines and summaries stay out of the chat', () => {
  const notice = (data: Entry['data']) => ({ id: 'n', botId: 'b', kind: 'notice', rev: 1, turn: 1, createdAt: 0, data }) as Entry
  assert.equal(isChat(notice({ text: 'Remembered: likes tea', memory: { status: 'done' } })), false)
  assert.equal(isChat(notice({ text: 'Updated people.md', memoryFile: { status: 'done' } })), false)
  assert.equal(isChat(notice({ text: 'Earlier context was summarized to make room.', compaction: { byHost: true } })), false)
  assert.equal(isChat(notice({ text: 'Stopped.' })), true)
})

test('a kept handoff leaves no line; a fresh conversation does', () => {
  const notice = (status: string) => ({ id: 'n', botId: 'b', kind: 'notice', rev: 1, turn: 1, createdAt: 0, data: { text: '…', handoff: { status } } }) as Entry
  assert.equal(isChat(notice('kept')), false)
  assert.equal(isChat(notice('sent')), true)
  assert.equal(isChat(notice('draft')), true)
})

const message = (kind: string, data: Entry['data'], id = 'e1'): Entry => ({ id, seq: 1, botId: 'b', rev: 1, kind, turn: 1, createdAt: 0, updatedAt: 0, data })

test('the user and final bot replies can be quoted, once the computer has them', () => {
  assert.equal(isReplyable(message('user', { text: 'hi' })), true)
  assert.equal(isReplyable(message('agent', { text: 'done', final: true })), true)
  assert.equal(isReplyable(message('agent', { text: 'narration' })), false)
  assert.equal(isReplyable(message('notice', { text: 'Stopped.' })), false)
  assert.equal(isReplyable(message('permission', { title: 'Run?' })), false)
  assert.equal(isReplyable(message('user', { text: 'sending' }, 'local-n')), false)
})

test('a quote names who wrote it and falls back to file names', () => {
  assert.deepEqual(quoteOf(message('user', { text: 'hi' })), { id: 'e1', author: 'user', text: 'hi' })
  assert.deepEqual(quoteOf(message('user', { text: 'one two three' }), ' two '), { id: 'e1', author: 'user', text: 'two', part: true }, 'the selected part stands for the message')
  assert.equal(quoteOf(message('user', { text: 'hi' }), '  ').part, undefined)
  assert.equal(quoteOf(message('agent', { text: 'yo', final: true, author: 'ann' })).author, 'ann')
  assert.equal(quoteOf(message('agent', { text: 'yo', final: true })).author, 'b')
  assert.equal(quoteOf(message('user', { text: '', attachments: [{ id: 'a', name: 'a.png', size: 1 }, { id: 'c', name: 'c.pdf', size: 1 }] })).text, 'a.png, c.pdf')
  assert.equal(quoteOf(message('user', { text: 'x'.repeat(900) })).text.length, 500)
})

test("a message's voice note plays in its bubble only when the computer marks its sound playable", () => {
  const file = (name: string, playsInChat?: boolean): SharedFile => ({ id: 'f1', name, size: 1000, sha256: 'a'.repeat(64), playsInChat })
  const note = file('note.m4a', true)
  assert.equal(voiceNoteOf({ text: 'Here is the plan.', voiceNote: true, files: [note] }), note)
  assert.equal(voiceNoteOf({ text: 'note.m4a (1000 bytes)', files: [note] }), undefined)
  assert.equal(voiceNoteOf({ text: 'Here is the plan.', voiceNote: true, files: [file('plan.pdf', false)] }), undefined)
  // An older computer doesn't mark it: the plain file card, whatever the name says.
  assert.equal(voiceNoteOf({ text: 'Here is the plan.', voiceNote: true, files: [file('note.m4a')] }), undefined)
})

test("a host before 2.57.0's bot status reads in today's words", () => {
  assert.deepEqual(['needsInput', 'error', 'needsYou', 'failed', 'working', undefined].map(botStatus), ['needsYou', 'failed', 'needsYou', 'failed', 'working', 'idle'])
})

test("a bot's dreaming settings read the host's defaults where it sends none or one this app doesn't know", () => {
  const bot = normalizeBot({ id: 'b', backend: 'claude', dreamModelRule: 'fastest' as never })
  assert.deepEqual([bot.dreamAgent, bot.dreamModelRule, bot.dreamModels], [null, 'cheapest', {}])
  assert.equal(normalizeBot({ id: 'b', dreamModelRule: 'perAgent' }).dreamModelRule, 'perAgent')
})

test('shared spaces preserve remoteMembers, sharedSpace metadata, and remote bot grouping', () => {
  const space = normalizeBot({
    id: 'space-work',
    kind: 'group',
    name: 'work',
    members: ['agent-a'],
    remoteMembers: [{ address: 'agent-b@mac-b', name: 'Agent b', computer: 'mac-b', avatarColor: 'coral', avatarShape: 'star' }],
    sharedSpace: { spaceId: 'work', network: 'home', origin: 'mac-a', version: 2 },
  })
  assert.equal(isSharedSpace(space), true)
  assert.equal(groupMemberCount(space), 2)
  const projected = remoteMemberAsBot(space.remoteMembers[0])
  assert.equal(projected.id, 'agent-b@mac-b')
  assert.equal(projected.name, 'Agent b')
  assert.equal(projected.avatarColor, 'coral')

  const net = {
    joined: true,
    networks: [{
      id: 'n1',
      name: 'home',
      computers: [
        { name: 'mac-a', me: true, online: true, agents: [{ id: 'agent-a', name: 'agent a', kind: 'codync' }] },
        { name: 'mac-b', me: false, online: true, agents: [
          { id: 'agent-b', name: 'Agent b', kind: 'codync', address: 'agent-b@mac-b', avatarColor: 'coral', avatarShape: 'star' },
          { id: 'cli-1', name: 'Claude CLI', kind: 'claude' },
        ] },
      ],
    }],
  } as unknown as NetworkView
  const groups = remoteBotGroups(net)
  assert.equal(groups.length, 1)
  assert.equal(remoteBotsForGroup(undefined, net).length, 0, 'an older host omits sharedSpaces')
  assert.equal(remoteBotsForGroup(false, net).length, 0)
  assert.equal(remoteBotsForGroup(true, net).length, 1)
  assert.equal(groups[0].computer, 'mac-b')
  assert.equal(groups[0].bots.length, 1)
  assert.equal(groups[0].bots[0].address, 'agent-b@mac-b')
})
