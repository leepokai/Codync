"""Mirror a finished Dev IPA to a second private install site. See docs/guides/ios-ota-mirror.md."""
import argparse
import fcntl
import hashlib
import html
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
from urllib.parse import quote
import zipfile

ROOT = Path.home() / ".codync-ota-mirror"
IPA = Path.home() / ".codync-ota/app.ipa"
SOURCES = ("macbook", "mac-mini")
LIMIT = 512 * 1024**2
BUNDLE = "com.pokai.Codync.ios.dev"


def digest(stream):
    checksum = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024**2), b""):
        checksum.update(chunk)
    return checksum.hexdigest()


def inspect_package(path):
    with zipfile.ZipFile(path) as archive:
        infos = [e for e in archive.infolist() if re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", e.filename)]
        if len(infos) != 1 or infos[0].file_size > 1024**2:
            raise ValueError("Expected one app with a readable Info.plist")
        info = plistlib.loads(archive.read(infos[0]))
        if info["CFBundleIdentifier"] != BUNDLE:
            raise ValueError("Expected Codync Dev")
        return str(info["CFBundleVersion"])


def store(stream, source, stamp, size, sha):
    if not 0 < size <= LIMIT or not 0 < stamp <= time.time_ns() + 120 * 10**9:
        raise ValueError("Invalid package size or build time")
    if not re.fullmatch("[a-f0-9]{64}", sha):
        raise ValueError("Invalid SHA-256")
    folder = ROOT / source
    folder.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        staged = Path(tmp) / "app.ipa"
        with staged.open("wb") as out:
            remaining = size
            while remaining:
                block = stream.read(min(remaining, 1024**2))
                if not block:
                    raise ValueError("Incomplete upload")
                out.write(block)
                remaining -= len(block)
        with staged.open("rb") as check:
            if digest(check) != sha:
                raise ValueError("Checksum mismatch")
        version = inspect_package(staged)
        # A delayed upload must not roll back a newer build.
        with (folder / "lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            current = folder / "current"
            previous = json.loads(current.read_text()) if current.exists() else None
            if previous and previous["stamp"] > stamp:
                raise ValueError("A newer IPA has already been published")
            dest = folder / sha
            dest.mkdir(exist_ok=True)
            staged.replace(dest / "app.ipa")
            meta = Path(tmp) / "meta"
            meta.write_text(json.dumps(dict(source=source, stamp=stamp, sha=sha, version=version)))
            meta.replace(dest / "meta")
            shutil.copyfile(dest / "meta", meta)
            if previous:
                os.utime(folder / previous["sha"], None)
            meta.replace(current)
            # Keep pinned downloads available during an update.
            for old in folder.iterdir():
                if old != dest and re.fullmatch("[a-f0-9]{64}", old.name) and old.is_dir():
                    if old.stat().st_mtime < time.time() - 86400:
                        shutil.rmtree(old)


def publish(source, remote, force):
    # A local receipt is only a polling optimization. Never advance it on a failed transfer.
    target = f"ssh-{remote}" if remote else "local"
    receipt = ROOT / f"sent-{source}-{target}"
    with (ROOT / f"publish-{source}.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if not IPA.exists():
            raise SystemExit("No finished IPA yet")
        with IPA.open("rb") as stream:
            st = os.fstat(stream.fileno())
            key = str((st.st_ino, st.st_mtime_ns, st.st_size))
            if not force and receipt.exists() and receipt.read_text() == key:
                return
            transfer(stream, st, source, remote)
            receipt.write_text(key)


def transfer(stream, st, source, remote):
    # ios-ota.sh replaces the file atomically. Hash and transfer the same open inode.
    if not 0 < st.st_size <= LIMIT:
        raise ValueError("Invalid package size")
    sha = digest(stream)
    args = source, st.st_mtime_ns, st.st_size, sha
    stream.seek(0)
    if not remote:
        store(stream, *args)
        return
    cmd = ["ssh", "-oBatchMode=yes", "-oConnectTimeout=15", remote,
           "python3 ~/.codync-ota-mirror/ios-ota-mirror.py receive", *map(str, args)]
    reply = subprocess.check_output(cmd, stdin=stream, timeout=600)
    if reply.strip() != sha.encode():
        raise ValueError("No matching receipt from mirror")


def current(source):
    names = SOURCES if source == "latest" else (source,)
    files = [ROOT / name / "current" for name in names]
    return max((json.loads(p.read_text()) for p in files if p.exists()), key=lambda d: d["stamp"], default=None)


def manifest(origin, build):
    package = f"{origin}/{build['source']}/{build['sha']}/app.ipa"
    meta = {"bundle-identifier": BUNDLE, "bundle-version": build["version"],
            "kind": "software", "title": "Codync Dev"}
    return plistlib.dumps({"items": [{"assets": [{"kind": "software-package", "url": package}], "metadata": meta}]})


def page(origin, build):
    link = quote(f"{origin}/{build['source']}/{build['sha']}/manifest.plist", safe="")
    source = html.escape(build["source"])
    version = html.escape(build["version"])
    return (f'<!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">'
            f'<title>Codync Dev</title><p>{source} · Build {version}</p>'
            f'<a href="itms-services://?action=download-manifest&amp;url={link}">Install Codync Dev</a>').encode()


class Handler(BaseHTTPRequestHandler):
    def do_HEAD(self):
        self.respond(False)

    def do_GET(self):
        self.respond(True)

    def respond(self, body):
        if self.headers.get("Host", "").lower() not in (self.server.host, self.server.host + ":443"):
            return self.send_error(421)
        path = self.path.partition("?")[0]
        match = re.fullmatch(r"/(macbook|mac-mini|latest)(?:/([a-f0-9]{64}))?(?:/(manifest\.plist|app\.ipa))?", path)
        if not match:
            return self.send_error(404)
        source, sha, name = match.groups()
        if (source == "latest" and sha) or (not sha and name == "app.ipa"):
            return self.send_error(404)
        try:
            if sha:
                folder = ROOT / source / sha
                build = json.loads((folder / "meta").read_text())
                if name == "app.ipa":
                    return self.download(folder / name, body)
            else:
                build = current(source)
        except FileNotFoundError:
            return self.send_error(404)
        if not build:
            return self.send_error(404)
        origin = "https://" + self.server.host
        content = manifest(origin, build) if name else page(origin, build)
        self.send_response(200)
        self.headers_for("application/xml" if name else "text/html; charset=utf-8", len(content))
        if body:
            self.wfile.write(content)

    def headers_for(self, mime, length):
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(length))
        self.send_header("Cache-Control", "private, no-store")
        self.end_headers()

    def download(self, path, body):
        with path.open("rb") as stream:
            size = os.fstat(stream.fileno()).st_size
            start, end = 0, size - 1
            if "Range" in self.headers:
                m = re.fullmatch(r"bytes=(\d{0,15})-(\d{0,15})", self.headers["Range"])
                if not m or not any(m.groups()):
                    return self.send_error(416)
                left, right = m.groups()
                start = int(left) if left else max(0, size - int(right))
                if left and right:
                    end = min(end, int(right))
                if start > end:
                    self.send_response(416)
                    self.send_header("Content-Range", f"bytes */{size}")
                    return self.headers_for("application/octet-stream", 0)
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            else:
                self.send_response(200)
            self.send_header("Accept-Ranges", "bytes")
            self.headers_for("application/octet-stream", end - start + 1)
            if body:
                stream.seek(start)
                while stream.tell() <= end:
                    chunk = stream.read(min(128 * 1024, end + 1 - stream.tell()))
                    if not chunk:
                        break
                    self.wfile.write(chunk)


class Server(ThreadingHTTPServer):
    # Handshake on the worker thread. Read renewed certificates for each new connection.
    def tls(self):
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(self.cert, self.key)
        return context

    def finish_request(self, sock, addr):
        sock.settimeout(45)
        with self.tls().wrap_socket(sock, server_side=True) as conn:
            self.RequestHandlerClass(conn, addr, self)


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    send = commands.add_parser("publish")
    send.add_argument("source", choices=SOURCES)
    send.add_argument("--ssh")
    send.add_argument("--force", action="store_true")
    send.add_argument("--agent", action="store_true", help="Print a launchd plist instead of publishing")
    receive = commands.add_parser("receive")
    receive.add_argument("source", choices=SOURCES)
    receive.add_argument("stamp", type=int)
    receive.add_argument("size", type=int)
    receive.add_argument("sha")
    serve = commands.add_parser("serve")
    serve.add_argument("--host", required=True)
    serve.add_argument("--cert", required=True)
    serve.add_argument("--key", required=True)
    serve.add_argument("--port", type=int, default=19443)
    args = parser.parse_args()
    ROOT.mkdir(mode=0o700, exist_ok=True)
    if args.action == "publish":
        if args.ssh is not None and not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", args.ssh):
            parser.error("Use a local SSH alias")
        if args.agent:
            program = [sys.executable, str(Path(__file__).resolve()), "publish", args.source]
            if args.ssh:
                program.extend(["--ssh", args.ssh])
            job = {"Label": "dev.codync.ota-mirror." + args.source, "ProgramArguments": program,
                   "WatchPaths": [str(IPA)], "RunAtLoad": True, "StartInterval": 90,
                   "StandardErrorPath": str(ROOT / "publish.log")}
            sys.stdout.buffer.write(plistlib.dumps(job))
        else:
            publish(args.source, args.ssh, args.force)
    elif args.action == "receive":
        store(sys.stdin.buffer, args.source, args.stamp, args.size, args.sha)
        print(args.sha)
    else:
        if not re.fullmatch("[a-z0-9.-]+", args.host):
            parser.error("Expected a lowercase DNS name")
        with Server(("127.0.0.1", args.port), Handler) as server:
            server.host, server.cert, server.key = args.host, args.cert, args.key
            server.tls()  # Report an invalid certificate before accepting requests.
            server.serve_forever()


if __name__ == "__main__":
    main()
