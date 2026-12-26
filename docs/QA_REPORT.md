# Clean Linux installation and exploratory QA

This report separates reproducible product defects from fixture limitations and infrastructure interruptions. Tests use only original synthetic imagery, video, machine-spoken narration and calibration tones. No real model accounts or user media are involved.

## Round 1 — candidate build

Independent QA built the candidate from a fresh detached checkout (44b01e2), using an empty Cargo target directory on Debian 13.7 x86-64. The optimized release finished in 2m 50.293s with three build jobs. Its 6,591,432-byte executable was packaged into a 2,980,992-byte archive, extracted to a clean installation directory and launched via the packaged run.sh with Cargo absent from PATH. The local service responded in 0.068s.

Positive checks:
- Real workspace creation, local imports (moving video, original machine-spoken narration and calibration tone), proxy generation, and actual proxy decoding in the browser.
- Local generation created 22 editable clips in 5.47s; 323 sampled painted cursor events and up to four concurrent workers.
- Actual optional local Whisper returned eight word-timing groups for the known original utterance. Audio role, gain, fade and waveform controls worked.
- Timeline 2× zoom and inward three-frame trim, selected-clip refinement, stale/invalid scope rejection, and export cancellation removing scratch and partial files passed.
- 1366×768 and 1280×720 desktop control hit tests passed. The smaller desktop viewport exposed a defect below.
- The first retry export test was interrupted by cloud executor transport disconnection after successful cancellation; this interruption is not a product defect and is not counted as a pass. Independent retest is required.

## Reproducible defects

| ID | Severity | Reproduction and observed behavior | Expected behavior |
|---|---|---|---|
| QA-01 | P1 | At 1024×600 desktop viewport, Generate and Refine buttons are overlapped by timeline header; after importing video/audio and expanding proxy panel, Create proxy is also occluded. Hit testing returns a timeline element instead of the intended control. | All core controls remain reachable, with desktop scrolling when necessary; larger viewports remain usable. |
| QA-02 | P2 | Choose imported tone as Music and word timing, close Audio roles, reload before generation: role returns to Ignore and timing to segment, with no draft warning. | Draft role and timing choices survive reload per project, without leaking across projects. |
| QA-03 | P1 | With a selected poster scene, local Refine instruction "Do not switch the layout to hero" changed it to hero and incremented revision. | Unsupported/negated deterministic instructions are rejected without mutation instead of applying the opposite. |
| QA-04 | P2 | Mock revision plan first sets hero, then restores existing poster; final clip data is unchanged except revision, but two committed cursor events and an undo step were recorded. | Reject conflicting/repeated property or net-zero plans; never show edits that did not change the committed timeline. |
| QA-05 | P2 | After a manual import with all worker rows idle, the worker header displayed 1/9 because Human commits were counted as worker activity. | Count only actual active named workers in the current job; manual edits do not inflate active AI presence. |
| QA-06 | P2 | Real persisted speech caption starts frame 7/30; after restart JSON parsing shifted the f64 boundary slightly upward. Canvas fillText drew the caption on frame 8 but omitted frame 7, despite motion none and opacity 1. | Exact persisted frame values and consistently half-open frame membership, including real rendering and presence. |
| QA-07 | P3 | After executor interrupted export, restart left an empty generated frames/<job-id> scratch directory. | Exclusive workspace instance ownership and safe cleanup of only recognized derived job scratch, never project/media/export data. |

Independent retry from recovered install then passed a 15.0 s 720×1280 export with 450 H.264 frames, 15.0 s AAC, full decode, 267 actual source-video Canvas draws using original URLs (no proxy substitution), and no uncaught JS errors, in 35.72 s. Restart retained 22 clips, active project, asset isolation and durable undo/redo.

## Fix and retest

### Round 2 — repaired build

The QA agent independently checked out the exact repaired candidate 4479ac9, built native Linux release in 1m 28.936s with two jobs, packaged the 6,675,000-byte executable into a 3,019,837-byte archive including 130 dependency notices, extracted it into a separate fresh installation directory and launched without Cargo on PATH. Local service response: 0.061s.

| ID | Repair | Independent retest |
|---|---|---|
| QA-01 | Compact desktop (≤650px height, ≥760px width) has a dedicated scrollable workspace, non-shrinking action rows and sticky preview/header. | PASS: all core controls at 1024×600 actually actionable; proxy and Generate clicked in small viewport; generated Refine control accessible. Larger viewport regression also passed. |
| QA-02 | Per-project local draft role/timing persistence using asset IDs and enums; stale assets are pruned. | PASS: Music + Word mode survived reload; second project defaults independent; switch restored original preferences. |
| QA-03 | Deterministic local planner rejects unsupported negation, alternatives and conflicting intent rather than guessing. | PASS: exact negated request kept revision 39 and layout unchanged, with explicit unsupported-instruction message. |
| QA-04 | Duplicate/conflicting target-property assignments and net-zero plans rejected before durable commit. | PASS: exact hero→poster mock plan kept revision 39, zero commit events and no extra undo. |
| QA-05 | Count only actual named workers during active jobs. Manual Human events log without inflating count. | PASS: manual import idle 0/9; genuine generation showed concurrent workers and returned to 0/9. |
| QA-06 | Round-trip exact float parsing and shared tolerant half-open clip membership in rendering, layers, audio and presence. | PASS: real Canvas caption absent at frame 6, present at frame 7 and frame 8 before and after crash/restart. Persisted start exactly 0.23333333333333334; full project equality. |
| QA-07 | Exclusive workspace process lock; bind port before recovery; remove only recognized derived scratch from UUID job dirs. | PASS: competing same-workspace process denied; actual forced crash during active export; next startup removed orphan scratch and preserved unrelated marker, timeline and prior data. |

Additional fixed-install checks: local generation 22 clips in 7.99s; 295 observed real cursor samples with up to four simultaneous; actual word-timed speech, real video proxy, exact three-frame trim, waveform/gain/fades, scope/auth rejection, normal export cancellation, restart and durable undo/redo, cross-project media isolation. **Seven of seven initial defect retests passed.**

Final retry on the repaired clean install: actual 15.0 s 720×1280 H.264 video, 450 frames, 15.0 s AAC, independently decoded; 267 video-source Canvas draws used originals, no proxy substitution. Export elapsed 34.73 s. No uncaught browser JavaScript errors. The full independent round-2 harness reported **32 passes, zero failures**. No additional reproducible defect was found in the exercised workflows. Both clean-install test rounds were performed on cloud Debian Linux, not the user's physical laptop.

Remaining real-world limits (actual user laptop performance and live AI credentials, broad codec and language coverage, advanced semantic visual editing) are distinct from the confirmed defects. This is a tested local engineering MVP, not a claim of commercial-product parity.

# v0.7 independent clean-installed package QA

The separate QA lead compiled exact prefinal candidate `e40f9d2bae2d05d9badc9fa341521f71481a4075` from a fresh detached checkout and own release target (5m17.913s at two jobs amid other development). The 3,235,416-byte native portable archive included a 7,212,600-byte executable and 130 dependency notices. It was extracted into an isolated directory and started through the packaged launcher with no Cargo on PATH. It generated 12 editable clips. There were two independently reproduced user-facing product defects and a separate earlier development-detected interruption issue. The harness initially counted an invalid enum HTTP 422 as failure because it expected 400; correcting that schema-rejection test was not a product fix.

| Defect | Reproduction | Repair and independent final result |
|---|---|---|
| v0.7-QA01 (compact desktop) | At 1024×600, expanded proxy/visual tools and a scrolled Assets panel hid the Import and Audio roles header; actual hit tests returned Studio. | Sticky/nonshrinking accessible controls, temporary compact workspace expansion with proxy inspector open. In final packaged browser, all 13 empty and 17 loaded targets hit at 1366×768, 1280×720 and 1024×600; 1024 manual 17/17, real source/audio dialogs and native file chooser accessible after scrolling. PASS. |
| v0.7-QA02 (precision) | Real WebM source at exact requested media time sometimes presented preceding frame despite correct currentTime; frame 29 measured 4.264 px early (source frame step ~4.142px). Independent direct decoder reproduction had 9/90 stale pixels. | Tight seek completion tolerance plus actual presented-frame callback and bounded fallback for same-frame seeks. Targeted development verification 0/270 stale direct seeks, including 24 fps source/30 fps timeline. Final independently decoded original-only output passed all 45 frame marker assertions, max 0.449px (<1.8 px threshold); source bytes, cancellation and isolation preserved. PASS. |
| v0.7-QA03 (CLI cancellation) | SIGINT during resource/job acquisition could arrive before the CLI retained its acquired job ID; scratch remained until watchdog. | Signal deferral limited to acquisition boundaries; abort exactly owned job once known. Final independently installed CLI early SIGINT, mid SIGINT and late SIGTERM all exit 130, no orphan scratch/output, connected service and competing export preserved. PASS. |

The QA lead then checked out exact repaired code `bfa1b01274c509dcdac44b4451deee526ebd565a`, recompiled native Linux (3m26.993s, two jobs, cached dependencies) and made a fresh 3,263,200-byte archive with 7,266,960-byte native binary and 130 dependency notices. Fresh package launch without Cargo reached local service in 0.110s. **78 granular assertions passed, zero failed.** One optional public upstream query was intentionally not repeated because the separately delegated live source test already proved it; it is not an unresolved product defect. All 150 decoded headless export frame MD5s matched interactive rendering exactly. Actual audio role/waveform and decoded AAC gain/fades, caption boundary after restart, transition boundary/restart and decoded MP4, local visual measurement and automatic fit/explicit overrides, source guard/scoped credit export, project isolation, recovery, timeline and cursor, optional stock no-key and mock-reference UI checks passed. No new reproducible defects were found in exercised installed workflows. Actual individual laptop, live LLM, Pexels/YouTube keys, and diverse ASR/video codec/language datasets remain unverified. The previous optional Whisper English fixture results are not a substitute for these tests.

Root independently tested the static x86-64 musl build (7,404,048-byte executable, ELF static PIE with no dynamic NEEDED libraries; initial compressed archive 3,370,405 bytes). Actual portable extraction ran without Cargo and generated 12 clips; 45 optimized Rust unit tests and 27 JavaScript tests passed. Static shared-planner request counting/quota failure, actual 150-frame source/credits export, desktop controls and every original-source decoded marker passed; static max marker error was again 0.449px. These counts describe the tested scope only, not all possible inputs or comparative visual-quality parity.

# v0.8 native motion-design clean-installed QA

Independent QA initially rebuilt native candidate `cf28615` from a fresh target (3m25.109s, two jobs), extracted the 3,301,502-byte archive (7,286,464-byte native binary), and actually launched without Cargo. The broad prefinal run reported 100 PASS assertions; two test-fixture failures were corrected, and the corrected cinema fixture exposed one reproducible presentation issue.

| Finding | Fix and retest |
|---|---|
| GUI/CLI font discrepancy identified during development | Explicit system fonts and deterministic canonical metrics replaced generic monospace fallback. Final independent typography export decoded all 150 frame MD5s identical in GUI/CLI. |
| Warm-white title test expected RGB all above 225, despite requested #fff2d2 | Test compares against the actual requested color with tolerance: 6,068 matching pixels. No product repair needed. |
| Optional legacy fixture passed new typography to a prior binary; single-process browser teardown interrupted restored-style test | Test now temporarily removes the new field, compares true old-schema frames, restores and compares custom style, uses one explicit browser context. Product output was unchanged; actual checks passed. |
| Local Cinema plan showed redundant generic INTRO stamp and repeated supplied caption | Cinema-only local rule defaults omit synthetic stamps and duplicate/boilerplate captions, preserve meaningful longer supplied detail, and do not alter explicit provider overlays or Classic. Actual clean local plan and independent three-style fixture passed, including the longer cup detail. |
| Independent no-key test attempted to select disabled external-provider UI; later long-detail fixture incorrectly required every Cinema caption absent | Corrected harness to verify disabled provider and only reject generic/duplicate content. Actual 19/19 local fixture checks passed. No product repair needed for these two harness assumptions. |

Final candidate runtime `2ff5e3c405ae9df1d760aab29b12fdd99c6d328f` was independently rebuilt in 2m46s. Its 3,300,652-byte native archive contained a 7,289,680-byte executable; checksum checked, clean extraction started without Cargo, service response in 0.062 s. Final targeted independent log had 26 PASS plus the superseded long-detail harness assumption; separate corrected local-design rerun was 19/19 PASS. These counts overlap and are not added as distinct test cases. All exercised actual test groups passed after correction; no unresolved reproducible product defect in scope. The test-only single-context change `e3d2570` was replicated on the independent harness and run on the root build.

Verified: actual typed native typography and overflow gate, 150-frame GUI/CLI parity; native data card geometry and 60-frame encoded parity; combined atomic planner; clean/cinema old-schema regression and custom typography preservation, 60 actual decoded frames; legacy MCP, compact UI, project and recovery isolation, timed caption boundaries, timeline 51 genuine live cursor samples, all45 decoded moving-source markers max 0.449 px, actual 150-frame scoped credit export, original 150-frame GUI/CLI MD5, early/mid SIGINT and late SIGTERM clean ownership, competing export/output protection. The deliberately unused live upstream provider tests were not newly repeated; no real model key, physical laptop, general accuracy or performance claim.

Root optimized tests: 54 Rust and 38 JS. Static portable x86-64 musl executable 7,420,432 bytes, ELF static PIE with no dynamic NEEDED entries; pre-documentation archive 3,407,690 bytes, extraction/startup without Cargo 0.069 s and 12 editable clips. No new mandatory framework or bundled browser, FFmpeg, or fonts. System browser and FFmpeg remain required. Exact rendered fonts depend on installed system font families; tests used the same system fonts for GUI and CLI.
