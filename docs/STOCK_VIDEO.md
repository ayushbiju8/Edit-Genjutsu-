# Optional Pexels stock video

Set your own free Pexels API key as `EG_PEXELS_KEY` in the local server environment before starting Edit Genjutsu. Do not commit it or paste it into the web UI. The key is supplied only to the fixed Pexels REST API. In **Media → Find web media**, choose **Pexels silent stock videos**. Search with a public topic, review source pages/credits, then select up to three results. Find + generate uses the same explicit topic and editable workflow.

Pexels publishes videos without audio; files are nevertheless verified with FFprobe and fully decoded before being accepted. Only direct HTTPS Pexels CDN MP4 representations, one H.264 video track, 64–1280 pixels per axis, ≤30 seconds, ≤16 MiB, and 1–60 average fps are admitted. Legacy Vimeo links, HLS streams, redirects, arbitrary URLs, audio tracks, corruption and invalid metadata are rejected. The API is bounded to one 15-result page, ten eligible results, ten-minute search expiry, at most three imports per transaction, and the existing shared workspace web budget. No exact encoding quality or availability is guaranteed. A metadata recheck precedes every import; failure leaves the project unchanged. The original accepted representation, not a transcoded version, is retained, as are contributor and license links. This is not a YouTube downloader. Network calls are opt-in, not automatic background search.

Use source credits when publishing and check any identifiable-person, trademark, endorsement and other rights restrictions for your particular use. The free API requires attribution and is quota-limited; there is no paid service or rate-limit bypass.

Official references:
- API documentation and attribution rules: https://www.pexels.com/api/documentation/
- License: https://www.pexels.com/license/
- Pexels silent-video policy: https://help.pexels.com/hc/en-us/articles/43126081204505-Why-is-there-no-audio-on-my-video

Tests use original synthetic MP4 files and synthetic API response data. No live API key or third-party media download is needed. Live Pexels access remains unverified until a user configures their own key.
