# A scripted agent whose turn calls Codync's own MCP tools by the names other agents make up for them (Copilot's
# `chat-add_task`, Goose's `memory: read memory`, Hermes's, Gemini CLI's call id, OpenCode's line of code: each form is
# in host/src/agent/bot/own_tool.rs), beside calls that must keep the agent's own title: an outside server's tool, a
# command, and code that does more than one call. It holds a few seconds so the steps can be read, then replies. Used by
# apps/desktop/e2e/tool-call-titles.spec.ts.
import json,sys,threading,time
def send(m): sys.stdout.write(json.dumps(m)+"\n"); sys.stdout.flush()
def upd(u): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":u}})
memory={"file":"MEMORY.md"}
def task(title): return {"title":title,"brief":"Keep the return URL."}
calls=[
    # Codync's own, shown in its words.
    ("c1","chat-add_task",task("From Copilot")),
    ("c2","chat_add_task",task("From Kilo")),
    ("c3","chat: add task · From Goose",task("From Goose")),
    ("c4","add_task (chat MCP Server): "+json.dumps(task("From Qwen")),task("From Qwen")),
    ("c5","mcp__editor_chat_6050ea2f__add_task",task("From Hermes")),
    ("c6","MCP Tool add_task",{"ServerName":"chat","ToolName":"add_task","Arguments":task("From Antigravity")}),
    ("mcp_chat_add_task__mcp_chat_add_task_1797765248548_0","add_task(title: From Gemini)",task("From Gemini")),
    ("c8","execute",{"code":"return await tools.chat.add_task("+json.dumps(task("From OpenCode"))+");"}),
    ("c9","[js] Calling add_task",{"language":"js","code":"return await tool.mcp__chat_add_task("+json.dumps(task("From omp"))+");"}),
    # Its memory: bookkeeping, left out of the steps.
    ("m1","memory-read_memory",memory),
    ("m2","memory_read_memory",memory),
    ("m3","memory: read memory · MEMORY.md",memory),
    ("m4","read_memory (memory MCP Server): "+json.dumps(memory),memory),
    ("m5","mcp__editor_memory_6050ea2f__read_memory",memory),
    ("m6","MCP Tool read_memory",{"ServerName":"memory","ToolName":"read_memory","Arguments":memory}),
    ("mcp_memory_read_memory__mcp_memory_read_memory_1797765248548_1","read_memory(file: MEMORY.md)",memory),
    ("m8","execute",{"code":"return await tools.memory.read_memory("+json.dumps(memory)+");"}),
    ("m9","[js] Calling read_memory",{"language":"js","code":"return await tool.mcp__memory_read_memory("+json.dumps(memory)+");"}),
    # Not Codync's, or more than its call: as before.
    ("o1","mcp__linear__create_issue",{"title":"Login redirect"}),
    ("o2","memory-create_entities",{"entities":[]}),
    ("o3","ls memory_usage.txt",{"command":"ls memory_usage.txt"}),
    ("o4","Tidy up and read memory",{"code":"await tools.shell({\"command\":\"ls\"}); return await tools.memory.read_memory({\"file\":\"MEMORY.md\"});"}),
]
def turn(rid):
    for cid,title,raw in calls:
        upd({"sessionUpdate":"tool_call","toolCallId":cid,"title":title,"status":"completed","kind":"other","rawInput":raw})
    time.sleep(6)
    upd({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"All calls made."}})
    send({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"end_turn"}})
for line in sys.stdin:
    m=json.loads(line)
    meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new": send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt": threading.Thread(target=turn,args=(m["id"],)).start()
