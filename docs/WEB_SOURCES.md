# Web visual sourcing

Click **Find web media** in Assets & elements. Type an explicit public topic. No
project files, filenames, scripts, previous conversation, media bytes or model
API keys are sent to the search services (Wikimedia Commons and, when needed, Openverse). Search & review lists eligible results
and source/license links; select at most three to import them. **Find + generate
edit** automatically selects up to three suggested Commons matches or duration/aspect-ranked Pexels stock results (the upstream manual list remains unchanged), imports verified
originals into the current project, then uses the entered topic as the creative
brief for the selected planner, using exactly the newly imported assets as the candidate visual inventory. Plans that omit the selected visuals entirely are rejected before replacing the timeline. It replaces the timeline as normal generation
does; existing assets and undo history remain local. No media is sourced during
ordinary Generate unless the user explicitly uses this web feature.

For Commons, suggestions are computed locally from the eligible candidate
metadata: meaningful query/title word overlap, upstream search rank,
a modest short-side resolution preference, and lexical diversity. Exact
duplicate SHA-1 content (including MediaWiki hex/base36 representations)
and highly similar normalized titles are not recommended twice. When
titles give no matching words, upstream rank is the dominant fallback;
when title evidence exists, nonmatching titles are not auto-filled merely
to reach three. Fewer than three suggestions is a valid outcome. This is
not an image-recognition model, does not guarantee relevance or distinct
visual content, and does not send additional queries. All eligible upstream
results remain visible for manual review/selection. Missing/invalid
suggestions do not silently become the first three Commons images.

The keyless search currently uses the official [Commons imageinfo API](https://www.mediawiki.org/wiki/API:Imageinfo)
with bounded search results. If Commons full-text search is unavailable or yields no eligible assets, it makes one official [Openverse image search](https://api.openverse.org/v1/) request, filtered to Commons and BY/CC0/public-domain licenses. Only canonical Commons page IDs are taken from those results; Commons imageinfo supplies all authoritative metadata and actual URLs. An explicit HTTP 429 is not worked around. It checks returned file metadata, license label and
canonical URL, required author credit, restriction flags, file type and limits.
The first version accepts JPEG/PNG/WebP originals under CC BY, CC0, or explicitly
marked public domain, with conservative exclusions for ambiguous metadata, SA,
NC, ND, GFDL and reported restrictions. The user should confirm each source page
and rights for the intended use, especially any personality, privacy, trademark,
or jurisdiction-specific restrictions; automatic metadata does not constitute
legal clearance. See [Commons guidance on reuse](https://commons.wikimedia.org/wiki/Commons:Reusing_content_outside_Wikimedia).

The app shows plain text metadata and source links rather than hotlinking images.
Only opaque IDs from a bounded search in the active project/revision can be
downloaded. Requests use fixed HTTPS Commons/Openverse hosts, no redirects. TLS verification remains enabled; standard installed Linux CA bundles are included alongside public roots for system-trusted networks; metadata,
current license/source metadata rechecked immediately before download, original SHA-1 compared against the HTTPS metadata, content type, magic bytes, actual dimensions and FFmpeg decoding checked.
Each result is limited to 12 MiB / 24 megapixels, maximum 3 imports at a time,
24 sourced assets per project, 30 total visual assets through this path,
256 MiB sourced original bytes per workspace (accounted even across undo).
No arbitrary URL import, network playlist, SVG, executable or source audio fetch.
A failed download/validation or stale project is not committed; successful batch
is one undo step. Search cache expires after 10 minutes and is process-local.
A timeout or rate limit is reported without automatic retry or paid fallback.

The original file and structured provenance persist with the ordinary local
asset. Use **Save credits** in the source dialog to save project-wide credits.
A successful export creates a companion `.credits.txt` file for used web
assets, linked in the export UI. Include relevant credits/license/source links
with published output and identify edits. The sidecar doesn't automatically
burn attribution into frames; use the editor's text tools if the destination
requires credits onscreen. Keep the generated sidecar with the video.

The initial keyless Commons import path is still-image only. The source selector
also supports [optional Pexels stock videos](STOCK_VIDEO.md) using your own
server-side API key. The distinct [YouTube references](YOUTUBE_REFERENCES.md)
action can request up to five official metadata results when an API key is
configured; the keyless fallback is an ordinary search link. Neither path
downloads YouTube audio or video, captures playback, or bypasses restrictions.
No external music is fetched. Import only other legally obtained media.

Source searches may produce zero eligible results (including topics where the
available images are mostly share-alike licensed), or an upstream error. Try a
broader topic; results use source search ranking, not semantic image analysis.
No claim that arbitrary topics always have usable images. User-owned model
quotas remain separate.

Verification: Rust tests exercise strict Openverse page-ID discovery, metadata acceptance/rejection, ID/expiry
binding, actual locally generated image decode and failure cleanup, provenance
serialization and export-credit selection. See the source-specific live smoke
test for optional real metadata/download verification when Commons is available.
