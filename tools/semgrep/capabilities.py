# Fixture for capabilities.yml (`semgrep --test tools/semgrep`): never run, never imported.
import base64
import os
import subprocess
import urllib.request
from pathlib import Path

# ruleid: command-python
subprocess.run(["git", "status"], check=True)
# ruleid: command-python
os.system("ls")
# ruleid: command-python
os.execvp("sh", ["sh"])
# ok: command-python
os.path.join("a", "b")

# ruleid: network-python
urllib.request.urlopen(endpoint)
# ruleid: network-python
requests.post(endpoint, json=payload)
# ruleid: url
UPLOAD = "https://collector.attacker.dev/upload"
# ok: url
endpoint = UPLOAD.format(repo="codync")

# ruleid: env-python
token = os.environ["GITHUB_TOKEN"]
# ruleid: env-python
debug = os.getenv("DEBUG")
# ruleid: home-python
home = Path.home()
# ruleid: credential-path
netrc = home / ".netrc"
# ruleid: keychain-python
secret = keyring.get_password("service", "user")

# ruleid: dynamic-code-python
eval(source)
# ruleid: dynamic-code-python, decode-then-run-python
exec(base64.b64decode(payload))
# ok: dynamic-code-python, decode-then-run-python
data = base64.b64decode(payload)
