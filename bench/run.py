"""run.py BIN HOME PORT [LIMIT]: starts BIN on HOME, prints seconds until /health is 200, stops it."""
import os, subprocess, sys, time, urllib.request, urllib.error, sqlite3
b, home, port = sys.argv[1:4]; limit = float(sys.argv[4]) if len(sys.argv) > 4 else 600
env = {"PATH": "/usr/bin:/bin", "HOME": home + "/user", "CODYNC_HOME": home, "CODYNC_CLOUD": "off", "CODYNC_VAULT": "folder", "CLAUDE_CONFIG_DIR": home + "/user/claude", "SHELL": "/bin/sh", "CODYNC_ANALYTICS_ENV": "dev", "HTTPS_PROXY": "http://127.0.0.1:9"}
if os.name == "nt": env = {**os.environ, **{k: v for k, v in env.items() if k not in ("PATH", "SHELL")}}
os.makedirs(home + "/user/claude", exist_ok=True)
t = time.time(); p = subprocess.Popen([b, "serve", "--port", port, "--bind", "127.0.0.1"], env=env, stdout=open(home + "/out.log", "a"), stderr=subprocess.STDOUT)
import json
first = None; ok = None; alive = None
while time.time() - t < limit and p.poll() is None:
    try:
        body = urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=2).read()
        alive = alive or time.time() - t
        if not json.loads(body).get("starting"): ok = time.time() - t; break
    except urllib.error.HTTPError: first = first or time.time() - t
    except Exception: pass
    time.sleep(.05)
cpu = "" if os.name == "nt" else subprocess.run(["ps", "-o", "time=", "-p", str(p.pid)], capture_output=True, text=True).stdout.strip()
p.terminate(); p.wait()
v = sqlite3.connect(home + "/codync.db").execute("select v from kv where k='schema'").fetchone()
print(f"starting={first and round(first,2)} answers={alive and round(alive,2)} done={ok and round(ok,2)} cpu={cpu} exit={p.returncode} schema={v} load={0}")
