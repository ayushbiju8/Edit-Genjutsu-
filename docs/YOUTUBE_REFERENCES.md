# Optional YouTube reference discovery

In **Find web media**, enter an explicit public topic and choose **Find YouTube
references**. This is a separate opt-in search action, not part of Generate or
the Commons import request. It requests up to five video metadata results from
the official YouTube Data API v3 and shows titles, channels and watch links.
Results are transient (not in project files, saved history or export credits);
closing the dialog, changing the topic or project clears them.

To enable metadata results, create a user-owned API key in Google Cloud with
YouTube Data API v3 enabled and restrict the key to that API. Launch the editor
with `EG_YOUTUBE_KEY` in its local process environment (do not paste credentials
into the editor, a brief, GitHub, logs or a shared file). The server sends the
key in the Google API-key header, not in the URL or to the browser. A missing
key shows only a manually opened YouTube search link, with no API call. Access
and quota limits are set by your Google project; the editor makes one bounded
request per explicit click, does not retry, request quota increases or fall
back to paid services or scraping. Do not enable billing for the editor merely
to use this optional feature. See the Google documentation for current limits.

Only the typed public topic is supplied as search metadata; no project details,
filenames, media, script or private notes are sent. No third-party thumbnails,
iframes or playback scripts are loaded. Links point to YouTube and are opened
by the user. The editor does not download YouTube videos, separate audio,
capture playback, transcribe external videos, bypass restrictions or import
those references. A link is not a license to reuse the underlying content.
Use only legitimately obtained and authorized media for the actual project.

Implementation and provider terms:
- [YouTube search.list reference](https://developers.google.com/youtube/data/reference/rest/v3/search/list)
- [YouTube Data API overview and quotas](https://developers.google.com/youtube/data/getting-started)
- [Google API-key security guidance](https://docs.cloud.google.com/docs/authentication/api-keys-best-practices)
- [YouTube API developer policies](https://developers.google.com/youtube/terms/developer-policies)
- [YouTube branding guidelines](https://developers.google.com/youtube/terms/branding-guidelines)
- [Google privacy policy](https://policies.google.com/privacy)
- [YouTube Terms of Service](https://www.youtube.com/t/terms)

The small red YouTube attribution icon embedded as unchanged PNG bytes in
`web/youtube.mjs` comes from Google's approved [small-use icon archive](https://developers.google.com/static/youtube/images/youtube-small-use-icons.zip).
The icon is a YouTube trademark subject to the branding guidelines, not
relicensed by this repository's software license.

Verification: Rust tests check the exact fixed HTTPS request and header (no
real key), metadata restrictions, URL construction, duplicate/size limits, and
mock HTTP success/quota/redirect errors. Browser regression checks actual
unconfigured local route and link-only UI, plus mock-intercepted result
presentation (not live YouTube results). An actual YouTube account/key is not
required to run the tests; live API access is not claimed.
