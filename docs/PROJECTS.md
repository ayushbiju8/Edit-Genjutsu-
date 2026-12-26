# Local projects

The top-bar project picker opens another saved edit without losing the active
timeline; the + button creates a named, empty project. Projects switch only
while workers, export and media imports are idle. Undo and redo survive app
restarts, separately for each project (bounded to 64 snapshots per direction).
Opening increments the revision across projects so a stale edit request cannot
silently modify a different timeline.

Workspace data lives under EG_DATA:

- active.json records the selected project ID.
- projects/<id>.json stores the name, current timeline, undo and redo together
  as an atomic, compact JSON transaction.
- media/ retains UUID-named uploads. Each project can reference and request
  only its own active asset list; undo/redo may bring previously imported
  objects back into that list. Existing source and export paths stay compatible.
- exports/ keeps successfully completed files. There is no automatic deletion
  or project garbage collector.

An existing single-project project.json is migrated on first startup. It is
not removed or overwritten. A repeat startup loads the workspace rather than
re-importing it. Invalid saved documents fail visibly instead of being replaced
with a blank edit. Writes use file synchronization followed by atomic rename
and directory synchronization where supported.

API: GET /api/projects lists projects and active ID; POST /api/projects with
{"label":"Project name"} creates and opens; POST /api/projects/open with
{"id":"..."} opens. They use the existing local mutation token. UI writes also
supply X-EG-Project to reject stale project context. GET /api/state includes
project_id and project_label and supports project_id in the incremental query.

Verification:
- cargo test includes migration and independent storage roundtrip.
- python3 tests/projects_smoke.py exercises migration, authenticated create,
  asset isolation, stale edits, busy-job lockouts and durable history after
  restarting the real service.
- python3 tests/projects_browser.py exercises the actual picker, project dialog,
  timeline isolation, multi-tab refresh and restart. It uses the existing
  Playwright/Chromium development setup.

No external account or new runtime library is required.
