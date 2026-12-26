#!/usr/bin/env python3
"""Optional local export client. Python standard library + installed Chromium.

The editor's own Canvas frame loop renders the ordinary export snapshot; no
separate renderer, Python media stack, cloud service, or browser is bundled.
"""
import argparse
from contextlib import contextmanager
import base64
import hashlib
import json
import os
import pathlib
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent
if ROOT.name == "scripts":
    ROOT = ROOT.parent
ID = re.compile(r"[0-9a-f]{32}\Z")
STARTUP_SECONDS = 30
JSON_LIMIT = 32 * 1024 * 1024


class HeadlessError(Exception):
    pass


# An interrupt must not land between launching an owned process/creating an
# export job and assigning its identity. Defer delivery only during those
# bounded operations, then immediately unwind through ordinary cleanup.
_acquiring = 0
_interrupted = False


def request_interrupt(signum, frame):
    global _interrupted
    if _acquiring:
        _interrupted = True
        return
    raise KeyboardInterrupt


@contextmanager
def ownership_boundary():
    global _acquiring, _interrupted
    _acquiring += 1
    try:
        yield
    finally:
        _acquiring -= 1
        if not _acquiring and _interrupted:
            _interrupted = False
            raise KeyboardInterrupt


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


# Ignore HTTP proxy environment variables and never follow redirects. All
# requests contain exclusively loopback URLs constructed by this script.
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


def json_request(base, path, body=None, token=None, project=None, timeout=10):
    headers = {}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        if token:
            headers["X-EG-Token"] = token
        if project:
            headers["X-EG-Project"] = project
        data = json.dumps(body, separators=(",", ":")).encode()
    request = urllib.request.Request(base + path, data=data, headers=headers)
    try:
        with HTTP.open(request, timeout=timeout) as response:
            raw = response.read(JSON_LIMIT + 1)
            if len(raw) > JSON_LIMIT:
                raise HeadlessError("Editor response exceeded the local JSON limit")
            return json.loads(raw)
    except urllib.error.HTTPError as e:
        try:
            msg = json.loads(e.read(8192)).get("error", str(e))
        except Exception:
            msg = str(e)
        raise HeadlessError(f"Local editor {path}: {msg}") from None
    except (OSError, ValueError) as e:
        raise HeadlessError(f"Local editor {path}: {e}") from None


def executable(value):
    if not value:
        return None
    path = shutil.which(str(value))
    if path and os.access(path, os.X_OK):
        return str(pathlib.Path(path).resolve())
    return None


def find_binary(explicit):
    if explicit:
        return executable(explicit) or fail("Editor binary is not executable")
    candidates = [
        ROOT / "edit-genjutsu",
        pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release/edit-genjutsu",
        "edit-genjutsu",
    ]
    return next((p for candidate in candidates if (p := executable(candidate))), None) or fail(
        "Editor binary not found. Build cargo build --release --locked first, or pass --binary."
    )


def find_chromium(explicit):
    if explicit:
        return executable(explicit) or fail("Chromium path is not executable")
    if os.environ.get("EG_CHROMIUM"):
        return executable(os.environ["EG_CHROMIUM"]) or fail("EG_CHROMIUM is not executable")
    for name in ("chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "chrome"):
        if path := executable(name):
            return path
    raise HeadlessError("No installed Chromium/Chrome detected; pass --chromium PATH.")


def fail(message):
    raise HeadlessError(message)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def stop_process(proc):
    if proc is None:
        return
    # Only process groups this script started are terminated.
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
            proc.wait(timeout=5)
        except ProcessLookupError:
            pass
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait(timeout=5)
            except ProcessLookupError:
                pass
            except subprocess.TimeoutExpired:
                print("Could not confirm the spawned process stopped.", file=sys.stderr)


def tail_log(path):
    try:
        with open(path, "rb") as f:
            f.seek(max(0, path.stat().st_size - 1200))
            return f.read().decode(errors="replace").strip()
    except OSError:
        return ""


def check_alive(proc, message, log):
    if proc is not None and proc.poll() is not None:
        suffix = tail_log(log)
        raise HeadlessError(message + (": " + suffix if suffix else ""))


class DevTools:
    """Small, bounded RFC 6455 client for Chromium's local CDP page socket.

    Chromium sends uncompressed JSON text frames. Mask client frames, verify
    the handshake and accept only the selected loopback DevTools port.
    """

    def __init__(self, port, url, timeout):
        parsed = urllib.parse.urlparse(url)
        if (parsed.scheme != "ws" or parsed.hostname not in ("127.0.0.1", "localhost", "::1")
                or parsed.port != port or not parsed.path.startswith("/devtools/page/")
                or parsed.username or parsed.password or parsed.query or parsed.fragment):
            raise HeadlessError("Unexpected nonlocal Chromium DevTools URL")
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=timeout)
        self.stream = self.sock.makefile("rb")
        self.next_id = 1
        try:
            key = base64.b64encode(os.urandom(16)).decode()
            request = (
                f"GET {parsed.path} HTTP/1.1\r\n"
                f"Host: 127.0.0.1:{port}\r\n"
                "Upgrade: websocket\r\nConnection: Upgrade\r\n"
                f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            )
            self.sock.sendall(request.encode("ascii"))
            status = self.stream.readline(4096)
            headers = {}
            count = len(status)
            while True:
                line = self.stream.readline(4096)
                count += len(line)
                if not line or count > 16384:
                    raise HeadlessError("Invalid Chromium WebSocket handshake")
                if line == b"\r\n":
                    break
                name, sep, value = line.partition(b":")
                if not sep:
                    raise HeadlessError("Invalid Chromium WebSocket headers")
                headers[name.lower()] = value.strip()
            accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest())
            if b" 101 " not in status or headers.get(b"sec-websocket-accept") != accept:
                raise HeadlessError("Chromium rejected the local DevTools connection")
        except BaseException:
            self.close()
            raise

    def close(self):
        try:
            self.stream.close()
        finally:
            self.sock.close()

    def send_frame(self, payload, opcode=1):
        n = len(payload)
        if n > JSON_LIMIT:
            raise HeadlessError("Chromium command exceeded the local JSON limit")
        if n < 126:
            size = bytes([128 | n])
        elif n <= 65535:
            size = bytes([128 | 126]) + struct.pack("!H", n)
        else:
            size = bytes([128 | 127]) + struct.pack("!Q", n)
        mask = os.urandom(4)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(bytes([128 | opcode]) + size + mask + masked)

    def read_exact(self, n):
        raw = self.stream.read(n)
        if len(raw) != n:
            raise HeadlessError("Chromium DevTools connection closed")
        return raw

    def read_message(self, deadline):
        chunks = []
        total = 0
        while True:
            # Per-message application deadline, including fragmented frames.
            self.sock.settimeout(max(0.001, deadline - time.monotonic()))
            if time.monotonic() >= deadline:
                raise HeadlessError("Chromium response timed out")
            a, b = self.read_exact(2)
            fin = bool(a & 128)
            opcode = a & 15
            if a & 112 or b & 128:
                raise HeadlessError("Unexpected Chromium WebSocket frame")
            n = b & 127
            if n == 126:
                n = struct.unpack("!H", self.read_exact(2))[0]
            elif n == 127:
                n = struct.unpack("!Q", self.read_exact(8))[0]
            if n > JSON_LIMIT or total + n > JSON_LIMIT:
                raise HeadlessError("Chromium response exceeded the local JSON limit")
            data = self.read_exact(n)
            if opcode == 8:
                raise HeadlessError("Chromium closed its DevTools connection")
            if opcode == 9:
                self.send_frame(data, opcode=10)
                continue
            if opcode == 10:
                continue
            if opcode not in (0, 1):
                raise HeadlessError("Chromium did not return a JSON text message")
            chunks.append(data)
            total += n
            if fin:
                return json.loads(b"".join(chunks))

    def evaluate(self, expression, timeout=10):
        deadline = time.monotonic() + timeout
        self.sock.settimeout(timeout)
        ident = self.next_id
        self.next_id += 1
        message = {"id": ident, "method": "Runtime.evaluate",
                   "params": {"expression": expression, "returnByValue": True, "awaitPromise": False}}
        self.send_frame(json.dumps(message, separators=(",", ":")).encode())
        while True:
            response = self.read_message(deadline)
            if response.get("id") != ident:
                continue
            if "error" in response:
                raise HeadlessError("Chromium rejected the export command")
            result = response.get("result", {})
            if "exceptionDetails" in result:
                detail = result["exceptionDetails"]
                raise HeadlessError("Editor headless page error: " + detail.get("text", "JavaScript exception"))
            return result.get("result", {}).get("value")


def wait_session(base, proc, log, deadline):
    start = min(deadline, time.monotonic() + STARTUP_SECONDS)
    while time.monotonic() < start:
        if proc:
            check_alive(proc, "Editor could not start (is its workspace already in use?)", log)
            # Do not mistake a different process winning a port race for the
            # editor child we own. The editor prints this only after startup.
            if "Edit Genjutsu: " + base not in tail_log(log):
                time.sleep(.15)
                continue
        try:
            session = json_request(base, "/api/session", timeout=0.75)
            token = session.get("token")
            if not isinstance(token, str) or not token:
                raise HeadlessError("Unexpected local service (missing editor session token)")
            return token
        except HeadlessError:
            if proc is None:
                raise
            time.sleep(.15)
    raise HeadlessError("The local editor did not become ready")


def wait_target(profile, proc, log, url, deadline):
    start = min(deadline, time.monotonic() + STARTUP_SECONDS)
    while time.monotonic() < start:
        check_alive(proc, "Chromium failed to start", log)
        try:
            port = int((profile / "DevToolsActivePort").read_text().splitlines()[0])
            if not (1 <= port <= 65535):
                raise ValueError("bad local port")
            targets = json_request(f"http://127.0.0.1:{port}", "/json/list", timeout=.75)
            for target in targets:
                if target.get("type") == "page" and target.get("url") == url:
                    return DevTools(port, target["webSocketDebuggerUrl"], timeout=5)
        except (OSError, ValueError, KeyError, IndexError, HeadlessError):
            pass
        time.sleep(.2)
    raise HeadlessError("Chromium did not open the local headless editor page")


def copy_verified(base, url, dest, deadline, min_bytes=32):
    """Stream verified editor MP4 to a private sibling temp; never overwrite."""
    fd, temporary = tempfile.mkstemp(prefix=".edit-genjutsu-", suffix=".partial", dir=dest.parent)
    tmp = pathlib.Path(temporary)
    try:
        with os.fdopen(fd, "wb") as output, HTTP.open(base + url, timeout=10) as source:
            while True:
                if time.monotonic() >= deadline:
                    raise HeadlessError("Timed out while copying the verified local output")
                block = source.read(1024 * 1024)
                if not block:
                    break
                output.write(block)
            output.flush()
            os.fsync(output.fileno())
        if tmp.stat().st_size < min_bytes:
            raise HeadlessError("Verified local export was empty")
        try:
            os.link(tmp, dest)  # atomic publication, fails if anything exists
        except FileExistsError:
            raise HeadlessError(f"Destination already exists: {dest}") from None
    finally:
        tmp.unlink(missing_ok=True)


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=pathlib.Path, help="Existing workspace (default: EG_DATA or XDG data path)")
    parser.add_argument("--binary", help="Compiled editor binary")
    parser.add_argument("--project", help="Exact project ID or unique project label; default active project")
    parser.add_argument("--list-projects", action="store_true", help="List project IDs and labels, no browser required")
    parser.add_argument("--connect-port", type=int, help="Use an already running localhost editor; active project only")
    parser.add_argument("--port", type=int, help="Local port for private editor server (default: free ephemeral port)")
    parser.add_argument("--chromium", help="Installed Chromium executable; defaults to EG_CHROMIUM or PATH discovery")
    parser.add_argument("--chromium-arg", action="append", default=[],
                        choices=["--no-sandbox", "--single-process", "--disable-dev-shm-usage", "--disable-setuid-sandbox"],
                        help="Explicit browser compatibility flag (do not disable sandbox on ordinary desktop)")
    parser.add_argument("--quality", default="1080p", choices=["720p", "1080p"])
    parser.add_argument("--output", type=pathlib.Path, help="New output MP4 path; never overwritten")
    parser.add_argument("--timeout", type=int, default=1800, help="Total export deadline in seconds (1–7200)")
    args = parser.parse_args(argv)
    if not (1 <= args.timeout <= 7200):
        parser.error("--timeout must be between 1 and 7200 seconds")
    for port in (args.port, args.connect_port):
        if port is not None and not 1 <= port <= 65535:
            parser.error("Ports must be between 1 and 65535")
    if args.connect_port and (args.port or args.data or args.binary):
        parser.error("--connect-port cannot be combined with --port, --data or --binary")
    if args.list_projects and args.output:
        parser.error("--list-projects does not take an output")
    if not args.list_projects and args.output is None:
        parser.error("--output is required for export")
    return args


def run(args):
    # Resolve only parent, not target: dangling symlinks must count as existing.
    dest = None
    if args.output:
        output = args.output.expanduser().absolute()
        dest = output.parent.resolve() / output.name
        if not dest.parent.is_dir():
            raise HeadlessError("Output parent directory does not exist")
        if dest.suffix.lower() != ".mp4":
            raise HeadlessError("Output must have an .mp4 extension")
        if os.path.lexists(dest):
            raise HeadlessError(f"Destination already exists: {dest}")
    deadline = time.monotonic() + args.timeout
    editor = chromium = devtools = None
    job_id = token = project_id = None
    finished = False
    with tempfile.TemporaryDirectory(prefix="eg-headless-") as scratch:
        scratch = pathlib.Path(scratch)
        try:
            port = args.connect_port or args.port or free_port()
            base = f"http://127.0.0.1:{port}"
            if not args.connect_port:
                data = args.data or pathlib.Path(os.environ.get("EG_DATA", pathlib.Path(os.environ.get("XDG_DATA_HOME", pathlib.Path.home() / ".local/share")) / "edit-genjutsu"))
                data = data.expanduser().resolve()
                if not data.is_dir():
                    raise HeadlessError(f"Workspace not found: {data}. Create a saved project first.")
                binary = find_binary(args.binary)
                # Owned child must be the service we use, never an existing same-port service.
                with socket.socket() as check:
                    try:
                        check.bind(("127.0.0.1", port))
                    except OSError:
                        raise HeadlessError(f"Local port {port} is already in use. Use --connect-port only deliberately.") from None
                with open(scratch / "editor.log", "wb") as log, ownership_boundary():
                    editor = subprocess.Popen([binary], env=dict(os.environ, EG_DATA=str(data), EG_PORT=str(port)),
                                              stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            token = wait_session(base, editor, scratch / "editor.log", deadline)
            listing = json_request(base, "/api/projects")
            project_id = listing.get("active")
            projects = listing.get("projects", [])
            if not ID.fullmatch(project_id or "") or not isinstance(projects, list):
                raise HeadlessError("Unexpected project list from local editor")
            if args.list_projects:
                for item in projects:
                    mark = "*" if item.get("id") == project_id else " "
                    print(f"{mark} {item.get('id')}  {item.get('label')}")
                return
            if args.project:
                matches = [p for p in projects if p.get("id") == args.project]
                if not matches:
                    matches = [p for p in projects if p.get("label") == args.project]
                if len(matches) != 1 or not ID.fullmatch(matches[0].get("id") or ""):
                    raise HeadlessError("Project was not found or is ambiguous. Use --list-projects and pass its exact ID.")
                expected = matches[0]["id"]
                if expected != project_id:
                    if args.connect_port:
                        raise HeadlessError("The connected editor has a different active project; open the required project there first.")
                    json_request(base, "/api/projects/open", {"id": expected}, token, project_id)
                    project_id = expected
            snapshot = json_request(base, "/api/state")
            if snapshot.get("project_id") != project_id or snapshot.get("running"):
                raise HeadlessError("Project switched or an editing job is active")
            project = snapshot.get("project") or {}
            if not project.get("clips"):
                raise HeadlessError("The selected project is empty. Save an edit before exporting.")
            revision = project.get("revision")
            browser_binary = find_chromium(args.chromium)
            profile = scratch / "profile"
            url = base + "/#eg-headless"
            browser_args = [
                browser_binary, "--headless=new", "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0", f"--user-data-dir={profile}", "--no-first-run",
                "--no-default-browser-check", "--disable-background-networking", "--disable-component-update",
                "--disable-sync", "--disable-extensions", "--no-proxy-server", "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows", "--window-size=1440,900",
                *args.chromium_arg, url,
            ]
            with open(scratch / "chromium.log", "wb") as log, ownership_boundary():
                chromium = subprocess.Popen(browser_args, stdin=subprocess.DEVNULL, stdout=log,
                                            stderr=subprocess.STDOUT, start_new_session=True)
            devtools = wait_target(profile, chromium, scratch / "chromium.log", url, deadline)
            latest = min(deadline, time.monotonic() + STARTUP_SECONDS)
            ready = None
            while time.monotonic() < latest:
                check_alive(chromium, "Chromium closed", scratch / "chromium.log")
                ready = devtools.evaluate("window.__egHeadless?.ready() ?? null")
                if ready and ready.get("ready"):
                    break
                time.sleep(.15)
            if not ready or not ready.get("ready"):
                raise HeadlessError("The selected editor does not support headless export or did not become ready")
            if ready.get("projectId") != project_id or ready.get("revision") != revision or not ready.get("hasClips"):
                raise HeadlessError("Project changed while Chromium started; retry using a stable project")
            # The CLI owns this exact job ID, so a timeout/crash does not
            # leave an unknown export to abort.
            with ownership_boundary():
                job = json_request(base, "/api/export", {"revision": revision, "quality": args.quality},
                                   token, project_id)
                job_id = job.get("id")
                if not ID.fullmatch(job_id or ""):
                    job_id = None
                    raise HeadlessError("Unexpected export job ID from local editor")
            if job.get("project", {}).get("revision") != revision:
                raise HeadlessError("Editor export snapshot changed unexpectedly")
            start_expr = "window.__egHeadless.start(" + ",".join(
                json.dumps(v, separators=(",", ":"), ensure_ascii=True) for v in (job, project_id, revision)
            ) + ")"
            if devtools.evaluate(start_expr) is not True:
                raise HeadlessError("Headless page declined the export snapshot")
            last = -10
            while time.monotonic() < deadline:
                check_alive(chromium, "Chromium crashed during export", scratch / "chromium.log")
                if editor:
                    check_alive(editor, "Owned local editor stopped during export", scratch / "editor.log")
                status = devtools.evaluate("window.__egHeadless.status()")
                if not isinstance(status, dict):
                    raise HeadlessError("Missing headless export status")
                phase = status.get("phase")
                if phase == "done":
                    result = status.get("result") or {}
                    if (result.get("url") != f"/exports/{job_id}.mp4"
                            or any(result.get(k) != job.get(k) for k in ("width", "height", "frames"))):
                        raise HeadlessError("Editor returned unexpected export verification data")
                    finished = True
                    credits_url = result.get("credits_url")
                    credits_dest = dest.with_suffix(".credits.txt")
                    if credits_url:
                        if credits_url != f"/exports/{job_id}.credits.txt":
                            raise HeadlessError("Editor returned an unexpected credits URL")
                        if os.path.lexists(credits_dest):
                            raise HeadlessError(f"Credits destination already exists: {credits_dest}")
                    copy_verified(base, result["url"], dest, deadline)
                    if credits_url:
                        try:
                            copy_verified(base, credits_url, credits_dest, deadline, min_bytes=1)
                        except (HeadlessError, OSError) as e:
                            raise HeadlessError(f"Video saved at {dest}, but credits copy failed; original credits remain in the editor exports directory ({job_id}.credits.txt): {e}") from None
                        print(f"Credits: {credits_dest}")
                    print(f"Saved {dest} ({result['width']}x{result['height']}, {result['frames']} verified frames)")
                    return
                if phase == "error":
                    raise HeadlessError(status.get("error") or "Headless export failed")
                progress = int(status.get("progress", 0))
                if progress >= last + 5:
                    print(f"Export {progress}%: {status.get('message', '')}", file=sys.stderr, flush=True)
                    last = progress
                time.sleep(.2)
            raise HeadlessError("Headless export reached its configured timeout")
        finally:
            try:
                if job_id and not finished:
                    try:
                        json_request(base, f"/api/export/{job_id}/abort", {}, token, project_id, timeout=8)
                        print("Unfinished export cancelled.", file=sys.stderr, flush=True)
                    except HeadlessError as e:
                        # Never abort another job. The engine's existing abandoned
                        # export watchdog will eventually reap a lost connection.
                        print(f"Could not confirm cancellation of our job {job_id}: {e}", file=sys.stderr)
            finally:
                try:
                    if devtools:
                        devtools.close()
                finally:
                    try:
                        stop_process(chromium)
                    finally:
                        stop_process(editor)


def main(argv=None):
    args = parse_args(argv)
    # SIGTERM from a job runner gets the same bounded cleanup path as Ctrl-C.
    signal.signal(signal.SIGTERM, request_interrupt)
    signal.signal(signal.SIGINT, request_interrupt)
    try:
        run(args)
        return 0
    except KeyboardInterrupt:
        print("Headless export interrupted.", file=sys.stderr)
        return 130
    except (HeadlessError, OSError, ValueError, KeyError) as e:
        print(f"Headless export: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
