"""ACP fixture publishing artifacts through the real built-in stdio chat MCP."""
import json
import os
import subprocess
import sys
from pathlib import Path

sessions = {}

def send(value):
    print(json.dumps(value), flush=True)

def pdf(text):
    stream = f'BT /F1 36 Tf 40 700 Td ({text}) Tj ET'
    objects = ['<</Type/Catalog/Pages 2 0 R>>', '<</Type/Pages/Kids[3 0 R]/Count 1>>',
               '<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>/Annots[<</Type/Annot/Subtype/Link/Border[0 0 0]/Rect[0 0 612 792]/A<</S/URI/URI(http://127.0.0.1:9/left)>>>>]>>',
               f'<</Length {len(stream)}>>\nstream\n{stream}\nendstream', '<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>']
    out, offsets = '%PDF-1.4\n', []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f'{number} 0 obj\n{body}\nendobj\n'
    start = len(out)
    out += f'xref\n0 {len(objects) + 1}\n0000000000 65535 f \n' + ''.join(f'{o:010} 00000 n \n' for o in offsets)
    return out + f'trailer\n<</Size {len(objects) + 1}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF'

def prompt(message):
    params = message['params']
    session = sessions[params['sessionId']]
    cwd = Path(session['cwd'])
    text = params['prompt'][0]['text']
    (cwd / 'last-prompt.txt').write_text(text)
    # In a group the prompt has the messages before too: only the newest asks for something.
    text = text.rsplit('<room_message', 1)[-1]
    tool = next(server for server in session['mcpServers'] if server['name'] == 'chat')
    with subprocess.Popen([tool['command'], *tool['args']], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=os.environ.copy()) as mcp:
        sequence = 0
        def request(method, arguments):
            nonlocal sequence
            sequence += 1
            mcp.stdin.write(json.dumps({'jsonrpc':'2.0', 'id':sequence, 'method':method, 'params':arguments}) + '\n')
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())['result']
        request('initialize', {'protocolVersion':'2025-06-18', 'capabilities':{}, 'clientInfo':{'name':'artifact-test','version':'1'}})
        names = [tool['name'] for tool in request('tools/list', {})['tools']]
        assert 'publish_artifact' in names and 'list_artifacts' in names
        def call(name, arguments):
            return request('tools/call', {'name':name, 'arguments':arguments})
        results = []
        if 'make-artifact' in text:
            (cwd / 'report.html').write_text('<h1>Weekly report</h1>')
            results.append(call('publish_artifact', {'path':'report.html', 'title':'Weekly report'}))
            results.append(call('publish_artifact', {'path':'report.html'}))
        elif 'tall-artifact' in text:
            stripes = ''.join(f'<p style="background:hsl({i * 37 % 360} 80% 60%);padding:24px;margin:0">Row {i}</p>' for i in range(40))
            (cwd / 'tall.html').write_text(f'<!doctype html><html><body style="margin:0;background:#eee"><h1 style="margin:0">Tall report</h1>{stripes}</body></html>')
            results.append(call('publish_artifact', {'path':'tall.html', 'title':'Tall report'}))
        elif 'sticky-artifact' in text:
            # A page with its own bar stuck to the top, and one stuck inside a box that scrolls on its own.
            rows = ''.join(f'<p style="padding:20px;margin:0">Line {i}</p>' for i in range(40))
            (cwd / 'sticky.html').write_text('<!doctype html><html><body style="margin:0;min-height:100vh">'
                '<nav id="bar" style="position:sticky;top:0;background:#203060;color:white;padding:14px">Sticky bar</nav>'
                '<div style="height:120px;overflow:auto"><div id="inner" style="position:sticky;top:0">Inner bar</div>'
                '<p style="height:400px">Inner</p></div>' + rows + '</body></html>')
            results.append(call('publish_artifact', {'path':'sticky.html', 'title':'Sticky report'}))
        elif 'layout-artifact' in text:
            # A comment before the doctype, a page sized to the window with its own scroller and a bottom bar, a fixed bar
            # held by a transformed box, and one whose top a class changes.
            (cwd / 'layout.html').write_text('<!-- layout -->\n<!doctype html><html><head><style>'
                'html,body{height:100%;margin:0;overflow:hidden}body{display:flex;flex-direction:column}'
                'main{flex:1;overflow:auto}#pin{position:fixed;top:0;right:0}#pin.low{top:48px}</style></head><body>'
                '<section id="held" style="transform:translateZ(0);height:80px"><div id="held-bar" style="position:fixed;top:0">Held bar</div></section>'
                '<main><p style="height:2000px">Layout report</p></main><div id="pin">Pin</div>'
                '<footer id="footer" style="height:40px">Bottom</footer></body></html>')
            results.append(call('publish_artifact', {'path':'layout.html', 'title':'Layout report'}))
        elif 'absolute-artifact' in text:
            # A full-page element placed from the window with no positioned ancestor, a bar in it, and a skip link above the top.
            (cwd / 'absolute.html').write_text('<!doctype html><html><body>'
                '<a id="skip" href="#page" style="position:absolute;top:-40px">Skip</a>'
                '<main id="page" style="position:absolute;inset:0;overflow:auto"><button id="first" style="position:absolute;top:0">First control</button>'
                '<p style="height:2000px">Absolute report</p></main></body></html>')
            results.append(call('publish_artifact', {'path':'absolute.html', 'title':'Absolute report'}))
        elif 'bottom-artifact' in text:
            # What a page has at its bottom: a button at the foot of a section as tall as the window (`height: 100%`), one
            # at the very end of a long page, below a field, and one pinned to the window; "More", below that section,
            # shows beside the folded message box. Each but the field counts its clicks in its name.
            def counts(tag, name):
                count = "this.dataset.n = +(this.dataset.n || 0) + 1; this.textContent = this.title + ' ' + this.dataset.n"
                return f'<{tag} id="{name.split()[0].lower()}" title="{name}" onclick="{count}">{name}</{tag}>'
            (cwd / 'bottom.html').write_text('<!doctype html><html><head><style>'
                'html,body{height:100%;margin:0}#window{height:100%;display:flex;flex-direction:column}main{flex:1}'
                'p{height:1600px;margin:0}button,input{width:50%;height:48px;font-size:16px}input{display:block;box-sizing:border-box}'
                '#pinned{position:fixed;bottom:0;right:0}</style></head><body>'
                f'<section id="window"><main>Bottom report</main><div>{counts("button", "Foot button")}</div></section>'
                f'{counts("p", "More")}<input aria-label="Your name">{counts("button", "Last button")}{counts("button", "Pinned button")}</body></html>')
            results.append(call('publish_artifact', {'path':'bottom.html', 'title':'Bottom report'}))
        elif 'quiet-new' in text:
            (cwd / 'report.html').write_text('<h1>Weekly report</h1>')
            results.append(call('publish_artifact', {'path':'report.html', 'title':'Weekly report', 'notify':False}))
        elif 'quiet-update' in text:
            artifact = json.loads(call('list_artifacts', {})['content'][0]['text'])['artifacts'][0]
            (cwd / 'report.html').write_text(Path(artifact['path']).read_text() + '<p>Quiet fix</p>')
            results.append(call('publish_artifact', {'path':'report.html', 'artifact':artifact['id'], 'notify':False}))
        elif 'update-artifact' in text:
            artifact = json.loads(call('list_artifacts', {})['content'][0]['text'])['artifacts'][0]
            html = Path(artifact['path']).read_text() + '<p>Updated</p>'
            (cwd / 'report.html').write_text(html)
            results.append(call('publish_artifact', {'path':'report.html', 'artifact':artifact['id']}))
        elif 'share-previews' in text:
            (cwd / 'homework.pdf').write_text(pdf('Preview works'))
            (cwd / 'page.html').write_text('<h1>Source</h1><script>document.title = "ran"</script>')
            (cwd / 'locked.pdf').write_text('not a pdf')
            for name in ['homework.pdf', 'page.html', 'locked.pdf']:
                results.append(call('send_file', {'path':name}))
        elif 'share-file' in text:
            (cwd / 'notes.txt').write_text('notes')
            results.append(call('send_file', {'path':'notes.txt'}))
        (cwd / 'artifact-results.json').write_text(json.dumps(results))
        mcp.stdin.close()
    send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':params['sessionId'],'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':'Done.'}}}})
    return {'stopReason':'end_turn'}

for line in sys.stdin:
    message = json.loads(line)
    method = message.get('method')
    if method == 'initialize':
        result = {'protocolVersion':1,'agentCapabilities':{'loadSession':True}}
    elif method in ['session/new', 'session/load']:
        session_id = message['params'].get('sessionId', 'artifact-test-' + str(len(sessions)))
        sessions[session_id] = message['params']
        result = {'sessionId':session_id}
    elif method == 'session/prompt':
        result = prompt(message)
    else:
        continue
    send({'jsonrpc':'2.0','id':message['id'],'result':result})
