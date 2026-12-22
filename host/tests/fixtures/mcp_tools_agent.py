# A scripted agent whose turn calls MCP tools every way agents title them: Claude's `mcp__chat__…` (Codex's dotted `chat.add_task` is covered by host unit tests, as only a Codex bot reads it), an outside server's tool that fails, and an
# approval titled as Claude's adapter does (`github-create_pull_request: create_pull_request`) whose arguments hold a
# token. The turn waits for the approval, holds a few seconds so the steps can be read, then replies. Used by
# apps/desktop/e2e/tool-call-titles.spec.ts and apps/maestro/tool-call-titles.yaml.
import json,sys,threading,time
answered=threading.Event()
def send(m): sys.stdout.write(json.dumps(m)+"\n"); sys.stdout.flush()
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":u}})
def call(cid,title,raw,status="completed",kind=None):
    u={"sessionUpdate":"tool_call","toolCallId":cid,"title":title,"status":status,"rawInput":raw}
    if kind: u["kind"]=kind
    upd(u)
def turn(rid):
    call("t1","mcp__chat__add_task",{"title":"Fix login redirect","brief":"Keep the return URL across sign-in."},kind="other")
    call("t2","mcp__chat__send_message",{"to":"thread:nope","text":"Also check the API page."},kind="other")
    call("t4","mcp__linear__create_issue",{"team":"ENG","title":"Login redirect"},status="failed",kind="other")
    call("t5","mcp__github__create_pull_request",{"title":"Fix login redirect","head":"fix/login","base":"dev","token":"ghp_secret123"},status="pending",kind="other")
    send({"jsonrpc":"2.0","id":900,"method":"session/request_permission","params":{"sessionId":"s1",
        "toolCall":{"toolCallId":"t5","title":"github-create_pull_request: create_pull_request","kind":"other",
            "rawInput":{"title":"Fix login redirect","head":"fix/login","base":"dev","token":"ghp_secret123"}},
        "options":[{"optionId":"allow","name":"Allow once","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}})
    answered.wait(120)
    upd({"sessionUpdate":"tool_call_update","toolCallId":"t5","status":"completed","content":[{"type":"content","content":{"type":"text","text":"https://github.com/example/app/pull/812"}}]})
    time.sleep(5)
    upd({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Opened the pull request."}})
    send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
for line in sys.stdin:
    m=json.loads(line)
    meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt": threading.Thread(target=turn,args=(m["id"],)).start()
    elif m.get("id")==900 and "method" not in m: answered.set()
