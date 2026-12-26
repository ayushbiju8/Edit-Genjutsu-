# Native editable celebration effects
These are original local vector graphics rendered in the same Canvas
composition used for preview and MP4 export, not stock overlays, emoji
artwork, or generated footage. Each is an ordinary Graphics clip with style:

- `celebrate_balloons`: pastel shaded balloon clusters and moving strings.
- `celebrate_confetti`: sparse top/side ribbon and dot confetti.
- `celebrate_glow`: subtle warm animated edge light.
- `celebrate_sticker`: small frosted vector cake with a flickering candle;
  optional short authored text.
- `celebrate_sparkle`: softly twinkling decorative stars along the edges.

Add them in Elements or choose the Graphics style in the inspector; edit
timing, accent, sticker text, scale, position, rotation and opacity through
the normal controls/keyframes. No downloaded media or dependencies. Default
geometry adapts to portrait and landscape; the central x=.22–.78, y=.20–.75
area is reserved for people / cake, but deliberate user transforms can move
overlays. Paint is deterministic from clip ID/style/time, not random per frame.
Unkeyed overlays ease in/out; authored opacity keyframes take precedence so
the exact explicit opacity is applied once. For readable composition, use a
few brief accents around meaningful moments rather than constant clutter.

## Autonomous birthday Highlights

A birthday brief now generates these editable graphics along with an opening
greeting and closing wish, without altering the selected core footage,
moving dissolves, audio timing or requested output duration. Opening/closing
accents are brief, and middle accents follow existing scene boundaries.
Specify "no decorative effects", "titles only" or "plain" for the former
simple title treatment; "no balloons", "no confetti", "no glow",
"no stickers", and "no sparkles" independently disable those motifs.
Generic footage briefs do not acquire birthday overlays.
