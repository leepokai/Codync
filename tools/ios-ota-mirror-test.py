"""Exercise the mirror with isolated homes, a simulated SSH transport and real HTTP requests."""
import hashlib
import http.client
from http.server import ThreadingHTTPServer
import io
import os
from pathlib import Path
import plistlib
import runpy
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch
import zipfile

SCRIPT = Path(__file__).with_name("ios-ota-mirror.py").resolve()
mirror = runpy.run_path(str(SCRIPT))


def package(version, bundle="com.pokai.Codync.ios.dev"):
    data = io.BytesIO()
    info = {"CFBundleIdentifier": bundle, "CFBundleVersion": version}
    with zipfile.ZipFile(data, "w") as z:
        z.writestr("Payload/Dev.app/Info.plist", plistlib.dumps(info))
    return data.getvalue()


class MirrorTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.ipa = self.home / ".codync-ota/app.ipa"
        self.ipa.parent.mkdir()
        self.root = self.home / ".codync-ota-mirror"
        self.env = dict(os.environ, HOME=temp.name)
        self.handler = mirror["Handler"]
        root = patch.dict(self.handler.respond.__globals__, ROOT=self.root)
        root.start()
        self.addCleanup(root.stop)
        server = ThreadingHTTPServer(("127.0.0.1", 0), self.handler)
        server.host = "ota.example.org"
        self.port = server.server_port
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

    def cli(self, *args, data=b"", ok=True):
        proc = subprocess.run([sys.executable, str(SCRIPT), *args], env=self.env, input=data,
                              capture_output=True, timeout=15)
        self.assertEqual(proc.returncode == 0, ok, proc.stderr.decode())
        return proc.stdout

    def request(self, path, code=200, method="GET", **headers):
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=3)
        try:
            client.request(method, path, headers={"Host": "ota.example.org", **headers})
            response = client.getresponse()
            self.assertEqual(response.status, code)
            return response.read()
        finally:
            client.close()

    def link(self, source):
        item = plistlib.loads(self.request(f"/{source}/manifest.plist"))["items"][0]
        self.assertEqual(item["metadata"]["bundle-identifier"], "com.pokai.Codync.ios.dev")
        return item["assets"][0]["url"].removeprefix("https://ota.example.org")

    def test_latest_uses_source_time_and_old_links_keep_the_signed_bytes(self):
        self.request("/latest", 404)
        first = package("1")
        self.ipa.write_bytes(first)
        self.cli("publish", "macbook")
        link = self.link("latest")
        self.assertEqual(self.request(link), first)
        self.assertIn(b"itms-services://", self.request("/macbook"))
        self.ipa.write_bytes(package("2"))
        os.utime(self.ipa, (time.time() - 60,) * 2)
        self.cli("publish", "mac-mini")
        self.assertNotEqual(self.link("mac-mini"), link)
        self.assertEqual(self.link("latest"), link)
        self.ipa.write_bytes(package("3"))
        self.cli("publish", "macbook")
        self.assertNotEqual(self.link("macbook"), link)
        self.assertEqual(self.request(link), first)
        self.assertEqual(self.link(link.rsplit("/", 1)[0].lstrip("/")), link)
        self.assertEqual(self.request(link, 206, Range="bytes=0-3"), first[:4])
        self.assertEqual(self.request(link, 206, Range="bytes=-6"), first[-6:])
        self.request(link, 416, Range="bytes=1234567-")
        self.assertEqual(self.request(link, method="HEAD"), b"")
        package_bytes = self.request(self.link("latest"))
        self.assertEqual(self.ipa.read_bytes(), package_bytes)
        self.assertNotEqual(first, package_bytes)

    def test_failed_transfers_leave_the_current_package_in_place(self):
        first = package("1")
        self.ipa.write_bytes(first)
        self.cli("publish", "mac-mini")
        for bad, sent in [(first, first[:3]), (first, bytes(len(first))),
                          (package("2", "wrong.app"), package("2", "wrong.app"))]:
            self.cli("receive", "mac-mini", str(time.time_ns()), str(len(bad)),
                     hashlib.sha256(bad).hexdigest(), data=sent, ok=False)
        self.cli("receive", "mac-mini", "1", str(len(first)), hashlib.sha256(first).hexdigest(),
                 data=first, ok=False)
        self.assertEqual(self.request(self.link("latest")), first)

    def test_ssh_retries_after_missing_receipt_and_skips_unchanged_uploads(self):
        self.ipa.write_bytes(package("1"))
        ssh = self.home / "ssh"
        ssh.write_text("#!/bin/sh\nexit 0\n")
        ssh.chmod(0o700)
        self.env["PATH"] = str(self.home) + os.pathsep + self.env["PATH"]
        args = ("publish", "macbook", "--ssh", "mirror")
        self.cli(*args, ok=False)
        ssh.write_text('#!/bin/sh\nset -e\ntest "$3" = mirror\nshift 4\nexec "$PY" "$SCRIPT" receive "$@"\n')
        self.env.update(PY=sys.executable, SCRIPT=str(SCRIPT))
        self.cli(*args)
        self.assertEqual(self.request(self.link("macbook")), self.ipa.read_bytes())
        ssh.write_text("#!/bin/sh\nexit 1\n")
        self.cli(*args)
        self.cli(*args, "--force", ok=False)
        self.cli("publish", "macbook", "--ssh=-bad", ok=False)

    def test_agent_retries_without_writing_into_the_original_site(self):
        args = ("publish", "macbook", "--ssh", "mirror")
        job = plistlib.loads(self.cli(*args, "--agent"))
        self.assertEqual(job["ProgramArguments"][2:], list(args))
        self.assertEqual(job["WatchPaths"], [str(self.ipa)])
        self.assertEqual(job["StartInterval"], 90)
        self.assertFalse(self.ipa.exists())

    def test_private_files_and_unknown_hosts_are_not_served(self):
        self.request("/latest", 421, Host="elsewhere.example.org")
        for path in ("/macbook/current", "/../secret", "/latest/app.ipa", "/macbook/%2e%2e/app.ipa"):
            self.request(path, 404)


if __name__ == "__main__":
    unittest.main()
