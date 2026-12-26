# Skills library

Edit Genjutsu can import local **Agent Skills-style** instructions that you
own or have permission to copy. Open **Skills** beside Creative direction.
Import `SKILL.md`, a skill folder, or a ZIP containing one skill. Read the
license and select the explicit permission checkbox before importing. The
library belongs to the local workspace, not the published project. It
survives a restart, and a skill can be replaced or deleted deliberately. The local library supports up to 32 skills.

## Compatibility

[Agent Skills specification](https://agentskills.io/specification) describes
a skill as Markdown instructions with YAML metadata and optional resources.
Genjutsu supports the metadata and scoped text references. It inventories
other package files (including scripts and binary assets) but does not
extract, install, execute or send those files to a planner. Local file and
ZIP paths are checked and resource/context sizes are bounded. Review the
actual text and reference inventory before selecting it.

The importer accepts one skill per folder or ordinary single-disk ZIP:
`SKILL.md` at the archive root, or one named folder matching the
frontmatter's skill name. ZIP files are limited to 10 MiB compressed,
20 MiB declared expansion, and 128 directory entries (at most 40 resource
files), with UTF-8 text and safe relative paths. ZIP64, spanned/encrypted
archives, unsupported codecs, nested ZIPs, links, duplicate/overlapping
paths and inconsistent headers are refused. The importer never extracts
files to the workspace. Text limits: 64 KiB for SKILL.md, 48 KiB per
supported reference, 192 KiB text per skill; the selected planner context
is capped at 64 KiB total, without silent truncation.

Search the local library by name or description; the UI can suggest
relevant entries from the current brief using metadata word overlap.
Suggestions are not automatic activations. Select up to two reviewed skills
for a job. Choose **FreeLLMAPI** with your configured local JSON chat gateway
and verify your upstream provider/quota. Explicitly approve sending the
selected instruction and readable reference text to that provider for
**this run**. Generate and Refine take immutable ID/revision/hash snapshots;
changes or deletions invalidate a stale selection. The same opt-in applies
separately to Refine. Only the selected text goes in the request; the library
does not go in the project brief or export metadata. The model produces the
existing structured plan, which Genjutsu validates before applying edits.
Imported instructions are untrusted creative guidance; they grant no
arbitrary command, file, network or tool privileges.

The deterministic Local planner cannot interpret arbitrary Markdown.
Imported skill injection into the Antigravity CLI is not enabled because
its separate configuration can expose shell/file/MCP tools. Ordinary
Antigravity planning, local editing, and native themes remain unchanged.
Some skills require tools, model capabilities, asset generators or scripts
that Genjutsu does not supply. Their import is not a guarantee they can be
fully executed. There is no automatic dependency installer, script runner
or paid fallback.

## External agent skills and marketplaces

If a marketplace or licensed provider does not permit saving its skills
locally, do not export their files to this library. Agensi, for example,
serves skills only through the [authorized signed-in agent connector](https://www.agensi.io/mcp).
Its terms prohibit extracting or saving its delivered skill content.
The Genjutsu local library is not a marketplace scraper or an Agensi
sign-in client. No purchase or connection is performed by import.

A user can instead use an authorized skill in a compatible external agent
and, separately, opt into Genjutsu's existing local stdio MCP editor
connection (`EG_ALLOW_MCP=1`, binary `--mcp`), as described in README.
Use only clients and skills you trust: the enabled bridge can inspect and
edit your local timeline. It has typed editing tools and cannot itself
run arbitrary shell scripts. External agent/marketplace compatibility
depends on that agent's configuration and has not been live-account tested.

## Security and performance

No package content is executed. The ZIP reader reads authorized text
directly from bounded entries, not by extracting a directory. Imported
licenses and required tools are informational; the user must check
permission, dependencies and intended use. No raw skills, private media,
or provider keys are shipped in example projects. The optional external
model's real skill-following capability depends on the configured model.
Local tests use original synthetic skill content and a localhost mock
model response; the native validated planning and editing/export pipeline
are real.
