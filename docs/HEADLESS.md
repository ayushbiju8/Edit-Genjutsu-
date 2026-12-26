# Optional unattended local exports

No browser tab or desktop session is required. The optional headless client
uses Python 3's standard library and your **already installed Chromium or
Chrome**, an isolated temporary browser profile, and the same Canvas
compositor and FFmpeg export endpoints as the interactive editor. Nothing is
uploaded; the editor and the temporary Chromium debugging socket bind only
to loopback. The package does not include a Chromium engine or Python runtime.

From a source checkout, first build the binary with cargo build --release --locked
(or use --binary /path/to/edit-genjutsu). The CLI resides at
scripts/headless-export.py in the source tree and packaged Linux archive.

## Examples

Close the interactive editor first if it is using the same workspace. The
client will start a private loopback editor service, using the existing
EG_DATA workspace or ~/.local/share/edit-genjutsu by default
(XDG_DATA_HOME is respected).

    python3 scripts/headless-export.py --list-projects
    python3 scripts/headless-export.py --project "My reel" --quality 720p --output ~/Videos/reel.mp4

Choose the exact project ID if labels are ambiguous. Opening a project in the
private editor selects that saved project in the workspace, leaving its
timeline and media unchanged. --data /path/to/workspace chooses an explicit
existing workspace. The output directory must already exist. The client will
not overwrite existing MP4 or credits files. It leaves the editor's original
verified output in its exports directory as usual.

A deliberately connected running local editor is supported:

    python3 scripts/headless-export.py --connect-port 7878 --output ~/Videos/reel.mp4

The connected service's active saved project is exported; the client refuses
to switch that service to a different project. Choose/finish the project in
the editor first. Existing workers, imports, proxies or exports must finish;
the client never cancels another job to obtain access. For a manually
installed browser, use --chromium /path/to/chromium or EG_CHROMIUM.

The CLI creates and tracks its normal export ID, passes the verified snapshot
to the local headless browser, and publishes the requested output path only
after the server has validated the frame count, dimensions and sampled decoded
video. A present credits sidecar is copied next to the requested MP4. Use
Ctrl-C or SIGTERM to cancel; the client aborts only its own export and stops
only its own spawned processes (not an explicitly connected service).
--timeout 3600 sets a one-hour total deadline; default is 1800 seconds.
A browser failure, timeout or server error is reported rather than claiming
success. If a connection disappears during cancellation, the server's
existing abandoned-export watchdog performs cleanup.

Keep Chromium's normal sandbox enabled on a regular machine. The explicit
--chromium-arg=--no-sandbox and other compatibility flags exist for unusually
restricted test containers, not for routine desktop use. Headless output
still uses the installed browser's actual codec and font support; unsupported
source codecs or missing system fonts can affect rendering as with the GUI.
This is unattended rendering, not a separate native compositor, remote render
farm, or background AI provider. No account or paid API call is involved.
