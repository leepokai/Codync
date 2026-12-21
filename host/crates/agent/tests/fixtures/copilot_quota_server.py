# A fake `copilot --headless --stdio`: answers `connect`, and refuses `account.getQuota` with the message in argv[1].
# Messages are framed with Content-Length headers, as the real server's are.
import json, sys

stdin, stdout = sys.stdin.buffer, sys.stdout.buffer


def read():
    length = None
    while True:
        line = stdin.readline()
        if not line:
            sys.exit(0)
        line = line.strip()
        if not line:
            break
        name, _, value = line.decode().partition(":")
        if name.lower() == "content-length":
            length = int(value)
    return json.loads(stdin.read(length))


def send(message):
    body = json.dumps(message).encode()
    stdout.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    stdout.flush()


while True:
    request = read()
    if request["method"] == "connect":
        send({"jsonrpc": "2.0", "id": request["id"], "result": {}})
    else:
        send({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32603, "message": sys.argv[1]}})
