# ACP agent replaying what Devin's mirror (devin 3000.17.16) sends for its subagents: their calls name the subagent
# in `subagent_context`, come with no status and are never updated; the only end is the subagent's own, an update on
# its agent id. The turn then waits on a permission card so the test can look at its steps before the turn's end.
import json,sys,threading
def send(m): sys.stdout.write(json.dumps(m)+"\n"); sys.stdout.flush()
pending={}
sid="s1"
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":u}})
def mirrored(call_id,title,kind,agent):
    upd({"sessionUpdate":"tool_call","toolCallId":call_id,"title":title,"kind":kind,
        "_meta":{"cognition.ai/inferenceToolName":kind,"cognition.ai/subagent_context":{"parentAgentId":agent}}})
def lifecycle(agent,what,status,extra):
    upd({"sessionUpdate":"tool_call_update","toolCallId":agent,"status":status,
        "_meta":{"cognition.ai/subagent_"+what:dict({"agentId":agent,"depth":1},**extra)}})
def launch(call_id,status):
    upd({"sessionUpdate":"tool_call","toolCallId":call_id,"title":"Run subagent","kind":"other","status":status,
        "_meta":{"cognition.ai/inferenceToolName":"run_subagent"}})
def turn(rid):
    # The turn's own long call: no subagent's, so it keeps running.
    upd({"sessionUpdate":"tool_call","toolCallId":"build","title":"cargo build","kind":"execute","status":"in_progress"})
    launch("run_subagent:0#2093fa","in_progress")
    lifecycle("c2a2bd0d","started","in_progress",{})
    mirrored("read:0#6c25fe","Read notes.txt","read","c2a2bd0d")
    mirrored("exec:1#9a01","ls","execute","c2a2bd0d")
    lifecycle("c2a2bd0d","completed","completed",{"success":True})
    upd({"sessionUpdate":"tool_call_update","toolCallId":"run_subagent:0#2093fa","status":"completed"})
    # A call the mirror reports only after its subagent's end.
    mirrored("read:2#77c3","Read late.txt","read","c2a2bd0d")
    # A subagent that fails.
    launch("run_subagent:1#51e0","in_progress")
    lifecycle("d3b1e7aa","started","in_progress",{})
    mirrored("grep:0#e1f2","Search todo","search","d3b1e7aa")
    lifecycle("d3b1e7aa","completed","completed",{"success":False})
    # The first subagent runs again under its own id: this call is still running.
    lifecycle("c2a2bd0d","started","in_progress",{"isBackground":False})
    mirrored("read:3#b7d0","Read again.txt","read","c2a2bd0d")
    ev=threading.Event(); pending[200]=ev
    send({"jsonrpc":"2.0","id":200,"method":"session/request_permission","params":{"sessionId":sid,
        "toolCall":{"toolCallId":"build","title":"cargo build","kind":"execute"},
        "options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"no","name":"Reject","kind":"reject_once"}]}})
    ev.wait()
    upd({"sessionUpdate":"tool_call_update","toolCallId":"build","status":"completed"})
    upd({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done"}})
    send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
for line in sys.stdin:
    m=json.loads(line)
    if "method" not in m:
        ev=pending.pop(m["id"],None)
        if ev: ev.set()
        continue
    meth=m["method"]
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":sid}})
    elif meth=="session/prompt": threading.Thread(target=turn,args=(m["id"],)).start()
    elif meth=="session/cancel":
        for k,ev in list(pending.items()): ev.set()
