# A scripted agent that mirrors a subagent's work as devin's ACP adapter does (3000.17.16 capture): the
# run_subagent launch updates normally, the subagent's start and end arrive as updates on its agent id (which
# no tool call has), and its calls arrive on the parent's session naming it in cognition.ai/subagent_context —
# with neither status nor content, and are never updated. A long-running call of the main agent's own outlasts
# the subagent; the turn then holds until `release-mirror` is in the folder, so the test can read the steps
# while the turn still runs.
import json,os,sys,threading,time
def send(m): sys.stdout.write(json.dumps(m)+"\n"); sys.stdout.flush()
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":u}})
def devin(tool,extra=None):
    meta={"cognition.ai/inferenceToolName":tool}
    meta.update(extra or {})
    return meta
def turn(rid):
    launch="run_subagent:0#abc123"
    agent="a1b2c3d4"
    upd({"sessionUpdate":"tool_call","toolCallId":launch,"title":"Ran explore subagent Probe",
        "rawInput":{"title":"Probe","task":"Look around","profile":"subagent_explore","is_background":False},
        "_meta":devin("run_subagent")})
    upd({"sessionUpdate":"tool_call_update","toolCallId":launch,"status":"in_progress","_meta":devin("run_subagent")})
    upd({"sessionUpdate":"tool_call_update","toolCallId":agent,"status":"in_progress",
        "_meta":{"cognition.ai/subagent_started":{"agentId":agent,"title":"Probe","depth":1,"isBackground":False}}})
    # The mirrored calls: no status, no content, and no update ever follows.
    upd({"sessionUpdate":"tool_call","toolCallId":"read:0#r1","title":"Read file","kind":"read",
        "rawInput":{"file_path":"notes.txt"},"_meta":devin("read",{"cognition.ai/subagent_context":{"parentAgentId":agent}})})
    upd({"sessionUpdate":"tool_call","toolCallId":"exec:1#e1","title":"ls","kind":"execute",
        "rawInput":{"command":"ls"},"_meta":devin("exec",{"cognition.ai/subagent_context":{"parentAgentId":agent}})})
    # The main agent's own long-running call, still going when the subagent ends.
    upd({"sessionUpdate":"tool_call","toolCallId":"build:0#m1","title":"cargo build","kind":"execute","status":"in_progress"})
    upd({"sessionUpdate":"tool_call_update","toolCallId":agent,"status":"completed",
        "_meta":{"cognition.ai/subagent_completed":{"agentId":agent,"success":True,"summary":"done","depth":1}}})
    upd({"sessionUpdate":"tool_call_update","toolCallId":launch,"status":"completed",
        "content":[{"type":"content","content":{"type":"text","text":"done"}}],"_meta":devin("run_subagent")})
    # A second subagent that fails; the mirror reports one of its calls only after its end.
    launch2="run_subagent:1#def456"
    agent2="b2c3d4e5"
    upd({"sessionUpdate":"tool_call","toolCallId":launch2,"title":"Ran explore subagent Sweep",
        "rawInput":{"title":"Sweep","task":"Look around","profile":"subagent_explore","is_background":False},
        "_meta":devin("run_subagent")})
    upd({"sessionUpdate":"tool_call_update","toolCallId":launch2,"status":"in_progress","_meta":devin("run_subagent")})
    upd({"sessionUpdate":"tool_call_update","toolCallId":agent2,"status":"in_progress",
        "_meta":{"cognition.ai/subagent_started":{"agentId":agent2,"title":"Sweep","depth":1,"isBackground":False}}})
    upd({"sessionUpdate":"tool_call","toolCallId":"grep:0#g1","title":"grep x","kind":"execute",
        "rawInput":{"pattern":"x"},"_meta":devin("exec",{"cognition.ai/subagent_context":{"parentAgentId":agent2}})})
    upd({"sessionUpdate":"tool_call_update","toolCallId":agent2,"status":"completed",
        "_meta":{"cognition.ai/subagent_completed":{"agentId":agent2,"success":False,"summary":"failed","depth":1}}})
    # Reported only after its subagent's end: it closes at once rather than spinning.
    upd({"sessionUpdate":"tool_call","toolCallId":"read:2#late","title":"Read file","kind":"read",
        "rawInput":{"file_path":"late.txt"},"_meta":devin("read",{"cognition.ai/subagent_context":{"parentAgentId":agent2}})})
    upd({"sessionUpdate":"tool_call_update","toolCallId":launch2,"status":"completed",
        "content":[{"type":"content","content":{"type":"text","text":"failed"}}],"_meta":devin("run_subagent")})
    deadline=time.time()+25
    while not os.path.exists("release-mirror") and time.time()<deadline: time.sleep(0.05)
    upd({"sessionUpdate":"tool_call_update","toolCallId":"build:0#m1","status":"completed"})
    upd({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Probe finished."}})
    send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
for line in sys.stdin:
    m=json.loads(line)
    meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt": threading.Thread(target=turn,args=(m["id"],)).start()
