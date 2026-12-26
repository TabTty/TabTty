# Split-pane highlight stability

This short diagnostic used a separate Windows x64 Release build from
a working tree based on `a85543a397d3c29528d432798655dfd0ea4662ad`.
It ran outside the delay measurements because checking every visible
row adds drawing-thread work.

The [fixture](../../../../tests/TabTty.App.Tests/HighlightStability.cs)
uses a 1250 × 720 WPF window with a live pane above a history pane.
Both show one 120-column, 40-row terminal with 120 seeded lines.
Each line is `ERROR code=dddd ` followed by 96 X characters. The
[comparison rules](../../../../tests/TabTty.App.Tests/HighlightComparison.cs)
apply background RGB 0x224262 to ERROR. Keep the rule set, panes and
100 ms delay fixed within each case. Run each of the two rule counts
with and without trimming the oldest rows as output arrives.

After warming the views, overwrite the last line twelve times and then
append twelve lines. In each sequence request 50 ms waits after the first
six updates and 175 ms waits after the remaining six. Let the views
settle after each sequence. Hold the history position during these
updates, then scroll it eight times by one row with 50 ms waits.

Across 376 completed pane draws, the fixture compared the next drawing
of 2,340 previously colored live rows and 4,176 previously colored history
rows while each row stayed visible with the same identity and text.
None lost the ERROR background. In each case, 24 new or changed rows
in the upper pane appeared without color. The upper pane then showed
18 transitions from uncolored to colored on unchanged text. A row can
change again before its idle delay expires. The lower pane had no
such transitions.

The probe also checked the presence of row drawings in both panes at
705 WPF rendering callbacks. It saw no empty pane at those callbacks.
This does not cover intermediate states between callbacks, individual
early returns before completing a viewport draw, every cell style or
physical display presentation.

## Reproduction

```powershell
dotnet build tests/TabTty.App.Tests -c Release -m:1 -p:UseSharedCompilation=false --artifacts-path artifacts/hl424
& artifacts/hl424/bin/TabTty.App.Tests/release/TabTty.App.Tests.exe --highlight-stability
```

## Console output

```text
Rules 10, retained 5000, draws 94, stable row comparisons 1641, new or changed 32, color losses 0, rendering callbacks 179, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1056, 0, 0, 0).
Rules 10, retained 120, draws 94, stable row comparisons 1617, new or changed 56, color losses 0, rendering callbacks 173, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1032, 0, 0, 0).
Rules 100, retained 5000, draws 94, stable row comparisons 1641, new or changed 32, color losses 0, rendering callbacks 176, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1056, 0, 0, 0).
Rules 100, retained 120, draws 94, stable row comparisons 1617, new or changed 56, color losses 0, rendering callbacks 177, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1032, 0, 0, 0).
```

## Binary last-write times and SHA-256

```text
TabTty.App.Tests.dll 2026-12-26T06:50:21.6446592+09:00 D9680DB458F1806D3BE373CC85377BFF6D4D37084709AD3C36ED3E3D47E54356
TabTty.dll 2026-12-26T06:48:16.4740824+09:00 AE38337E474243E99B9022DF4C3B6B29136256DF1DBBCDD8E8582FCE7DD9FE71
TabTty.Core.dll 2026-12-26T06:48:04.8966094+09:00 61BC9D005E48EF1CBEA581FCE785B6AAE9718346D511A64AB7CD5E6E5A978A90
tabtty_terminal.dll 2026-12-26T06:30:05.1372899+09:00 DBE9426D3C1B3B694DA67F7B999D67F22EE3ABDEEBBB9888D64009693BE3D14A
```

## Foreground-color follow-up

A separate run of the diagnostic using the
[comparison binaries](result.jsonl) repeated the background cases
and added two cases with the [architecture workload](../../../../tests/TabTty.App.Tests/ArchitectureWorkload.cs)
foreground palette. The workload itself was not run. Keep its ten
patterns and colors, and feed lines containing `INFO status index=dddd `
and 96 X characters. Inspect foreground brushes and glyph counts in
the WPF row drawings. The colored state requires four INFO glyphs in
`#80CBC4`, six status glyphs in `#81D4FA` and 96 X glyphs in `#B0BEC5`.
The white state requires all three colors absent and at least 106 white
glyphs.

With either retention limit, changing **only the index** twelve times
gave twelve white drawings of the edited text and six transitions back
to the rule colors on that text. The unchanged words are on the same
logical output line as the changing index. That line loses its old
matches on every edit and can regain them after it becomes idle. A
replacement can also arrive before matching starts. In contrast, among
the 1,170 live and 2,088 history comparisons where the whole previously
colored row retained both its identity and text, no loss was observed.
These are observations of the test drawings. They cannot establish
the cause of a visual change observed in a different run.

### Follow-up console output

```text
Rules 10, retained 5000, draws 94, stable row comparisons 1641, new or changed 32, color losses 0, rendering callbacks 180, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1056, 0, 0, 0).
Rules 10, retained 120, draws 94, stable row comparisons 1617, new or changed 56, color losses 0, rendering callbacks 181, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1032, 0, 0, 0).
Rules 100, retained 5000, draws 94, stable row comparisons 1641, new or changed 32, color losses 0, rendering callbacks 176, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1056, 0, 0, 0).
Rules 100, retained 120, draws 94, stable row comparisons 1617, new or changed 56, color losses 0, rendering callbacks 162, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1032, 0, 0, 0).
INFO/status/X during index edits only, white 12, then colored 6.
Rules 10, retained 5000, draws 94, stable row comparisons 1641, new or changed 32, color losses 0, rendering callbacks 181, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1056, 0, 0, 0).
INFO/status/X during index edits only, white 12, then colored 6.
Rules 10, retained 120, draws 94, stable row comparisons 1617, new or changed 56, color losses 0, rendering callbacks 181, empty pane samples 0.
Kept, lost, new or changed without color, then gained: top (585, 0, 24, 18), bottom (1032, 0, 0, 0).
```
