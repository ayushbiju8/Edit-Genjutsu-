# Fact Explainer: native public-topic research and editing

Choose **Fact Explainer** with the local planner, then **Research public
topic**. Enter an explicit public entity (not private data, an email
address, or a file path) and authorize the Wikidata lookup. The native
editor queries only the official Wikidata endpoint, using bounded result
and byte limits, no arbitrary URL fetching and no paid provider. Candidate
descriptions are for disambiguation only. A unique exact label may resolve
automatically when the bounded result is unambiguous; otherwise explicitly
choose the intended item.

If name search is unavailable or ambiguous and you already know the exact
public Wikidata item ID, change **Lookup method** to **Exact Wikidata QID**
and enter a single canonical ID (for example, `Q243`). Approve that separate
lookup. Genjutsu requests only the item's current identity from Wikidata;
review the returned English label, description and ID, then explicitly
select it and click **Use selected entity** before reviewing any facts.
Unknown, malformed, redirected or different IDs and unsupported labels
fail closed. This is an explicit alternate request, not an automatic
retry, a source-service bypass, or a guarantee that Wikidata is available.
It uses the same official endpoint as the standard name-search workflow.

The review shows selected supported statements, their source properties
and available reference metadata. The parser excludes deprecated,
conflicting, qualified, unsupported, or imprecise values rather than
guessing. This is a conservative extract of structured [CC0 Wikidata
data](https://www.wikidata.org/wiki/Wikidata:Licensing), not a full
research report, independent fact-check or an exhaustive account of
the topic. Review values and context before publishing. The exact native
pack is tied to the current project/revision; stale or fabricated IDs
fail closed. User-supplied arbitrary facts do not replace the pack.

Optional licensed photos: explicitly check the photo sourcing option in
the modal to search the selected public entity label on Commons. Existing
license/byte/hash checks and recommended IDs apply. At most three verified
images are imported. Because the import changes the project revision,
Genjutsu re-resolves the same exact entity using the chosen lookup method and compares the full reviewed
source snapshot before generating. If source data changes or lookup fails,
it requires renewed review, not a silent substitution. No new eligible
photos means a truthful fallback to existing locally matching photos or
original abstract native motion. No generated photographic claims.

The native plan creates an opening and selected factual beats timed from
the reviewed data and an estimated speech budget. The chosen duration is
a target, capped when the pack is small to avoid invented filler. Exact
fact labels and values appear on editable animated cards with Wikidata
item attribution. The native editorial layouts vary the label/value hierarchy
and photo placement; source images occupy separate contain-fit apertures
with modest push/pull motion, not behind the factual text plate. Existing
relevant/explicitly scoped local photos may illustrate the topic; they are
not evidence for a particular statement.
Source provenance including entity revision, statement IDs and available
reference URLs is saved with the project and included in the export
credits sidecar. Later edits require rechecking claims against those
sources. Ordinary timeline reset clears the old research snapshot.

## Optional narrated automatic export

If local Piper is already configured with an authorized voice, optionally
enable **Automatically narrate** inside the review dialog, and check the
editor's auto-export option if desired. The native plan saves exact
plain-text scripts based on selected source values. The existing local
batch narrator uses real WAV generation and measured fit; it either
commits every cue atomically or leaves the previous timeline untouched.
An auto-export requested for a narrated explainer waits for successful
audio completion. Failure/cancel/stale context never silently exports as
if it were narrated; use manual export if you intentionally want silence.
No music or external narration is invented. Local Piper setup is
optional and not included in the portable app package.

## Scope and limits

This is a native factual-video workflow, not broad agent web research or
automatic generation of video shots. Exact public statement sourcing,
visuals, and narration are separately validated; no claim of Manus
quality parity. Tests use original synthetic parser/Canvas fixtures and
explicitly requested public-topic integration checks, not private user
media or paid services.
