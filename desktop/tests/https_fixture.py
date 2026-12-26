"""Serve the disposable fetch repositories over loopback-only Smart HTTP."""

import base64
from contextlib import ExitStack
import hmac
from http.server import BaseHTTPRequestHandler
import json
import os
from pathlib import Path
import re
import secrets
from socketserver import ThreadingTCPServer
import ssl
import subprocess
from tempfile import TemporaryDirectory
from threading import Lock, Thread

from dogfood import external_path
from fetch_fixture import TABS, create
from fixture import git


HOST = "127.0.0.1"
REPOS = tuple(name + ".git" for name in TABS[:3])
PACK_PREFIX = re.compile(rb"(?:[0-9a-f]{4}(?:NAK|ACK [0-9a-f]{40})\n)+(?=PACK)")


def prepare(root):
    root = external_path(root)
    marker = root / ".https-fixture.json"
    fresh = not root.exists() or not any(root.iterdir())
    if fresh:
        create(root)
    elif marker.is_symlink() or not marker.is_file():
        raise ValueError("Choose a new directory or a previous HTTPS fixture")

    # Only reconfigure the very clones we created. A copied marker, a
    # replacement checkout or a redirected admin directory is insufficient.
    paths = [root, root / ".home", root / "expected.json"]
    paths.extend(root / name / ".git" for name in TABS)
    paths.extend(root / "remotes" / repo for repo in REPOS)
    if any(p.resolve() != p for p in paths) or any(p.is_symlink() for p in root.rglob("*")):
        raise ValueError("Unexpected link inside the HTTPS fixture")
    identity = [[p.stat().st_dev, p.stat().st_ino] for p in paths]
    if fresh:
        marker.write_text(json.dumps(identity))
    elif json.loads(marker.read_text()) != identity:
        raise ValueError("HTTPS fixture identity changed")


def certificate(folder, *, wrong_name=False):
    # Issue a short-lived leaf from a private CA. Neither goes into a system
    # store and the server never sends its private material to the app.
    config = folder / "openssl.cnf"
    address = "127.0.0.2" if wrong_name else HOST
    config.write_text(f"""[req]
distinguished_name = name
[name]
[ca_ext]
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
[server_ext]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature,keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = IP:{address}
authorityKeyIdentifier = keyid
""")
    env = {"PATH": os.environ["PATH"], "HOME": str(folder), "OPENSSL_CONF": str(config)}

    def openssl(*args):
        subprocess.run(["openssl", *args], env=env, cwd=folder, stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=15)

    request = ("req", "-new", "-newkey", "rsa:2048", "-nodes", "-sha256")
    openssl(*request, "-x509", "-days", "1", "-subj", "/CN=Demo CA", "-extensions", "ca_ext",
            "-keyout", "ca.key", "-out", "ca.pem")
    openssl(*request, "-subj", "/CN=127.0.0.1", "-keyout", "server.key", "-out", "server.csr")
    openssl("x509", "-req", "-in", "server.csr", "-days", "1", "-CA", "ca.pem",
            "-CAkey", "ca.key", "-set_serial", "1", "-extfile", str(config),
            "-extensions", "server_ext", "-out", "server.pem")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "server.pem", folder / "server.key")
    return context


def transfer(method, path, status, request, response):
    # Keep only the negotiated object IDs, never the raw request or headers.
    ids = {b"want": [], b"have": []}
    offset = 0
    while offset + 4 <= len(request):
        try:
            size = int(request[offset:offset + 4], 16)
        except ValueError:
            break
        if size == 0:
            offset += 4
            continue
        if size < 4 or offset + size > len(request):
            break
        fields = request[offset + 4:offset + size].split()
        if len(fields) >= 2 and fields[0] in ids and re.fullmatch(rb"[0-9a-f]{40}", fields[1]):
            ids[fields[0]].append(fields[1].decode("ascii"))
        offset += size

    # Smart HTTP v0 sends a raw pack after its acknowledgment. Count the
    # entire HTTP body separately so negotiation overhead stays visible.
    pack_bytes = objects = 0
    prefix = PACK_PREFIX.match(response)
    if prefix and len(response) >= prefix.end() + 12:
        pack_bytes = len(response) - prefix.end()
        objects = int.from_bytes(response[prefix.end() + 8:prefix.end() + 12], "big")
    if not re.fullmatch(r"/(atlas|comet|beacon|alias)\.git/(info/refs|git-upload-pack)", path):
        path = "<unknown>"
    return dict(method=method, path=path, status=status, response_bytes=len(response),
                wants=ids[b"want"], haves=ids[b"have"], pack_bytes=pack_bytes, objects=objects)


class Listener(ThreadingTCPServer):
    # Wrap in the worker so a stalled handshake cannot delay another group.
    def process_request_thread(self, request, address):
        request.settimeout(10)
        try:
            with self.context.wrap_socket(request, server_side=True) as secured:
                super().process_request_thread(secured, address)
        except OSError:
            pass

    def handle_error(self, request, address):
        # Request diagnostics could include authentication data.
        pass


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.respond()

    def do_POST(self):
        self.respond()

    def respond(self):
        owner = self.server.owner
        self.upload = b""
        path, _, query = self.path.partition("?")
        header = self.headers.get("Authorization", "").encode("latin1")
        auth = "none" if not header else "valid" if hmac.compare_digest(header, owner.basic) else "invalid"
        try:
            status, headers, body = self.route(owner, path, query, auth)
        except (OSError, ValueError, subprocess.SubprocessError):
            status, headers, body = 500, {}, b""
        stats = transfer(self.command, path, status, self.upload, body)
        with owner.lock:
            owner.transfers.append(stats)
            owner.events.append(dict(method=self.command, path=path, auth=auth, status=status))
        self.send_response(status)
        for key, value in headers.items():
            self.send_header(key, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        if self.command == "POST" and status == 200 and stats["pack_bytes"]:
            owner.sent_pack(path)

    def route(self, owner, path, query, auth):
        if self.server.sink:
            return 403, {}, b""
        repo, _, endpoint = path[1:].partition("/")
        repo = owner.aliases.get(repo, repo)
        if repo not in REPOS or self.headers.get("Host") != self.server.authority:
            return 404, {}, b""
        if self.command == "GET":
            if endpoint != "info/refs" or query != "service=git-upload-pack":
                return 404, {}, b""
        elif endpoint != "git-upload-pack" or query:
            return 404, {}, b""
        mode = owner.mode
        if mode == "redirect" or repo == "beacon.git":
            return 302, {"Location": owner.redirect + path}, b""
        if mode == "post-redirect" and self.command == "POST":
            return 307, {"Location": owner.redirect + path}, b""
        if mode == "error":
            return 500, {}, b""
        if mode == "deny" or (repo == "atlas.git" and auth != "valid"):
            return 401, {"WWW-Authenticate": 'Basic realm="Demo"'}, b""

        # Pass a fixed upload-pack request to CGI, never the incoming headers,
        # process environment, credentials, or client-selected programs.
        home = str(owner.root / ".home")
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1",
            "GIT_PROJECT_ROOT": str(owner.root / "remotes"), "GIT_HTTP_EXPORT_ALL": "1",
            "REQUEST_METHOD": self.command, "PATH_INFO": f"/{repo}/{endpoint}", "QUERY_STRING": query,
        }
        if self.headers.get("Git-Protocol") == "version=2":
            env["GIT_PROTOCOL"] = "version=2"
        if self.command == "POST":
            size = int(self.headers.get("Content-Length", "-1"))
            if not 0 <= size <= 1024 * 1024:
                return 413, {}, b""
            self.upload = self.rfile.read(size)
            env["CONTENT_TYPE"] = "application/x-git-upload-pack-request"
            env["CONTENT_LENGTH"] = str(size)
            if mode == "corrupt":
                return 200, {"Content-Type": "application/x-git-upload-pack-result"}, b"invalid packet"

        raw = subprocess.check_output(["git", "-c", "http.receivepack=false",
                                       "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
                                       "http-backend"],
                                      cwd=home, env=env, input=self.upload, stderr=subprocess.DEVNULL, timeout=10)
        headers, separator, body = raw.partition(b"\r\n\r\n")
        if not separator or b"Status:" in headers:
            return 500, {}, b""
        if self.command == "GET" and owner.after_advertisement:
            owner.after_advertisement()
        if self.command == "POST" and (prefix := PACK_PREFIX.match(body)):
            if mode == "bad-ack":
                body = b"0031ACK " + b"f" * 40 + b"\n" + body[prefix.end():]
            elif mode == "truncated":
                body = body[:-16]
        suffix = "advertisement" if self.command == "GET" else "result"
        return 200, {"Content-Type": "application/x-git-upload-pack-" + suffix}, body


class Server:
    def __init__(self, root, *, wrong_name=False):
        self.wrong_name = wrong_name
        self.root = external_path(Path(root))
        self.events = []
        self.transfers = []
        self.lock = Lock()
        self.mode = "normal"
        self.after_advertisement = None
        self.aliases = {}

    def sent_pack(self, path):
        pass

    def prepare(self):
        prepare(self.root)

    def __enter__(self):
        self.prepare()
        self.username = "demo-" + secrets.token_hex(8)
        self.token = secrets.token_urlsafe(24)
        self.basic = b"Basic " + base64.b64encode(f"{self.username}:{self.token}".encode())
        with ExitStack() as stack:
            folder = Path(stack.enter_context(TemporaryDirectory(dir=self.root.parent)))
            context = certificate(folder, wrong_name=self.wrong_name)
            self.ca = self.root.parent / "tls" / "ca.pem"
            self.ca.parent.mkdir(mode=0o700)
            stack.callback(self.ca.parent.rmdir)
            with self.ca.open("xb") as public:
                public.write((folder / "ca.pem").read_bytes())
            stack.callback(self.ca.unlink)

            def listen(sink):
                server = stack.enter_context(Listener((HOST, 0), Handler))
                server.owner, server.context, server.sink = self, context, sink
                server.authority = f"{HOST}:{server.server_address[1]}"
                thread = Thread(target=server.serve_forever, args=(0.05,), daemon=True)
                thread.start()
                stack.callback(thread.join)
                stack.callback(server.shutdown)
                return "https://" + server.authority

            # A different loopback port is a distinct origin. A client that
            # follows a redirect is observable without ever leaving the host.
            self.redirect = listen(True)
            self.base = listen(False)
            for name in TABS[:3]:
                git(self.root / name, "config", "--file", ".git/config", "remote.origin.url", f"{self.base}/{name}.git")
            self.stack = stack.pop_all()
        return self

    def __exit__(self, *args):
        self.stack.close()
