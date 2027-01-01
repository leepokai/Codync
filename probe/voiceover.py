"""voiceover.py <what> <app> : on the phone the flows left, starts the app with reach.dylib in it, opens the bot list, has a message
move the third bot on its computer, and does what VoiceOver's Move down and Move up do on the first. Prints the rows and the
computer's order after each, writes pictures to OUT. A probe, never merged. Ends 1 when a step passed a row that wasn't next to it."""
import json, os, random, string, subprocess, sys, time, urllib.parse, urllib.request

what, app = sys.argv[1], sys.argv[2]
out, temp = os.environ['OUT'], os.environ['RUNNER_TEMP']
device = open(f'{temp}/device').read().strip()
root = os.getcwd()
home = os.path.expanduser(f'~/.codync-dev-{os.path.basename(root)}')
token = open(f'{home}/token').read().strip()
run = ''.join(random.choices(string.ascii_lowercase + string.digits, k=4))
BUNDLE = 'com.pokai.Codync.ios.dev'


def call(url, body=None, headers={}):
    request = urllib.request.Request(url, data=None if body is None else json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(request, timeout=30) as answer: return json.loads(answer.read() or b'{}')


def api(method, **body):
    return call(f'http://127.0.0.1:19300/api/{method}', body, {'Authorization': f'Bearer {token}', 'Content-Type': 'application/json'})


def phone(path, **query):
    return call(f'http://127.0.0.1:19399{path}?{urllib.parse.urlencode(query, quote_via=urllib.parse.quote)}')


def until(check, what, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        try:
            got = check()
            if got: return got
        except OSError: pass
        time.sleep(0.5)
    picture('stuck')
    sys.exit(f'PROBE never: {what}')


def picture(name): subprocess.run(['xcrun', 'simctl', 'io', device, 'screenshot', f'{out}/{what}-{name}.png'], capture_output=True)


ids = {}
def bot(name): return api('updateBot', id=ids[name])['bot']
def say(name, text):
    api('send', botId=ids[name], text=text)
    until(lambda: not bot(name)['lastMine'] and text in bot(name)['lastMessage'], f'{name} answers {text}')


def rows():
    """The three bots' rows from the top down, with what VoiceOver reads of each."""
    found = [r for r in phone('/rows')['rows'] if r['label'].split(' ')[0] in ids and run in r['label'] and 'Move down' in r['actions']]
    seen = {}
    for r in sorted(found, key=lambda r: r['y']): seen.setdefault(r['label'].split(' ')[0], r)
    return list(seen.values())


def shown(): return [r['label'].split(' ')[0] for r in rows()]
def kept(): return sorted(ids, key=lambda name: bot(name)['position'])


print(f'PROBE == {what}: {app}')
subprocess.run(['xcrun', 'simctl', 'install', device, app], check=True)
api('setAutoOrder', enabled=True)
for name in ('Third', 'Second', 'First'):
    ids[name] = api('createBot', name=f'{name} {run}', backend='custom', connectors=[], skills=[], notify=False,
                    command=f"python3 -X utf8 -u '{root}/host/tests/fixtures/mode_agent.py' --brief")['bot']['id']
    say(name, 'hello')
    api('markRead', botId=ids[name])
bad = 0
try:
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], capture_output=True)
    env = dict(os.environ, SIMCTL_CHILD_DYLD_INSERT_LIBRARIES=f'{temp}/reach.dylib')
    print(subprocess.run(['xcrun', 'simctl', 'launch', device, BUNDLE, '-reviewInvitationOff', '1'], env=env, capture_output=True, text=True).stdout.strip())
    until(lambda: phone('/rows') is not None, 'the app answers', 90)
    # The button with two lines, by what VoiceOver does on a double tap; then the rows.
    opened = False
    for _ in range(30):
        try: opened = bool(phone('/press', id='open-drawer').get('pressed'))
        except OSError: pass
        if opened: break
        time.sleep(1)
    if not opened:
        print('PROBE the button did not answer:', [r for r in phone('/all')['rows'] if r['id'] == 'open-drawer'])
        open(f'{root}/apps/maestro/zz-open.yaml', 'w').write('appId: com.pokai.Codync.ios.dev\n---\n- runFlow: subflows/open-drawer.yaml\n')
        print(subprocess.run(['node', 'tools/maestro-run.mjs', '--ci', '--flows', 'zz-open.yaml'], capture_output=True, text=True).stdout[-600:])
    until(lambda: len(rows()) == 3, 'the three rows', 60)
    time.sleep(2)
    print('PROBE the list opens as', shown(), '; the computer has', kept())
    say('Third', 'news')
    until(lambda: any(r['value'] == 'Unread' for r in rows() if r['label'].startswith('Third')), 'the third row says Unread')
    time.sleep(1)
    print('PROBE a message to Third: the list', shown(), '; the computer', kept())
    for r in rows(): print('PROBE   ', {k: r[k] for k in ('label', 'value', 'selected', 'y', 'actions')})
    picture('1-held')
    first, before = shown(), kept()
    assert first == ['First', 'Second', 'Third'] and before == ['Third', 'First', 'Second'], 'the list did not keep its rows'
    def step(action, row, expected):
        global bad
        said = phone('/act', row=f'{row} {run}', name=action)
        time.sleep(2.5)
        now, there = shown(), kept()
        good = now == expected and there == expected
        bad |= not good
        print(f'PROBE {action} on {row} (done: {said.get("done")}): the list {now}; the computer {there}; expected {expected}: {"as it should" if good else "WRONG"}')
        picture(f'2-{action.replace(" ", "-").lower()}-{int(time.time()) % 1000}')
    step('Move down', 'First', ['Second', 'First', 'Third'])
    step('Move up', 'First', ['First', 'Second', 'Third'])
    step('Move up', 'First', ['First', 'Second', 'Third'])
    # The step leads to the order the computer already has, so nothing is sent: the rows have to follow all the same.
    say('Second', 'more')
    until(lambda: any(r['value'] == 'Unread' for r in rows() if r['label'].startswith('Second')), 'the second row says Unread')
    time.sleep(1)
    print('PROBE a message to Second: the list', shown(), '; the computer', kept())
    step('Move down', 'First', ['Second', 'First', 'Third'])
finally:
    for id in ids.values():
        try: api('deleteBot', botId=id)
        except OSError as error: print('PROBE not deleted', error)
    api('setAutoOrder', enabled=False)
    subprocess.run(['xcrun', 'simctl', 'terminate', device, BUNDLE], capture_output=True)
sys.exit(1 if bad else 0)
