# Terminal interaction checks

Use a live connection with known profile values and a peer that captures
sent bytes. Check each screen, the peer and each selected file separately.
The [terminal rules](terminal-and-encodings.md#keyboard-and-mouse),
[recording examples](terminal-log-format.md#exact-output-acceptance-examples)
and [clipboard contract](session-and-recording.md#clipboard-paste) define
the expected results.

## Input and local echo

| Action | Expected result |
| --- | --- |
| Connect with the transport defaults. Send Enter and Backspace. | SSH uses CR and DEL, Telnet CRLF and DEL, serial CR and BS. Check Telnet data escaping separately. Changing the mapping does not change Delete or clipboard newlines. |
| Enable local echo on a serial session. Receive `prompt> `, then type `help` and Enter on a fresh normal row. | Terminal records `prompt> help\r\n`. Raw and Text contain the received prompt only. |
| Type `abc`, Backspace, `X` and Enter with local echo. Repeat with both Backspace mappings. | Backspace moves left, leaving `c` in place until `X` overwrites it. Terminal records `abX\r\n`. |
| Send navigation, Delete, Escape and function keys. Split an incoming sequence across echoed text. | The keys add no local display operations. An incomplete receive sequence stays with its source. A locally sent Escape does not consume the next printable character. |
| Compose and commit text using an IME. Test conversion Enter, independent Enter, cancellation, unencodable input and a tab change during composition. | Only the valid committed result is sent once. Conversion Enter adds no Enter key. No composition is replayed into another connection. |
| Change the session echo setting and reconnect. | The saved policy applies. SSH has no local echo. Telnet follows negotiation by default. Serial defaults to off. |

## Paste and pacing

- Test exactly 1,024 source bytes without a newline, then add one UTF-16
  unit. The first goes directly to the peer. The second needs confirmation.
  A single trailing CR or LF also requires confirmation. Cancel sends
  nothing. The default limit is 512 MiB of UTF-16 source.
- Change clipboard contents during preview. Send uses the reviewed text.
  Confirm literal ESC or NUL rejects the whole operation before any start
  marker. TAB, CR, LF and generated JIS shifts remain valid. Unencodable
  text sends nothing. Bracketed paste adds one pair of delimiters when
  enabled and no extra newline.
- Set character delay to 10 ms and additional line delay to 100 ms.
  For `AB\r\nC` the three waits are 10, 10 and 110 ms. The estimated
  additional wait is 130 ms. No wait splits CRLF or a grapheme.
  Soft wraps and codec framing add no waits.
- Accept with Remember enabled, then open another window. The pair is
  shared. Cancel leaves it intact. Accepting with Remember cleared uses
  the edited values for that paste and clears the saved pair. Restart
  resets both values to zero and clears the checkbox.
- Stop during a wait. Discard unsent payload and complete the required
  encoding and bracket closure on a healthy connection. Do not replay
  any part on reconnect. Reception, recording, copy and search continue.

## Search, selection and mouse

- Find a literal match across a soft wrap and try the same search across
  a hard break. Only the first matches. Check off-screen history and a
  retained disconnected tab. No operation reads a log file or reconnects.
- At five columns, copying soft-wrapped `ABCDEF` produces `ABCDEF`.
  A selected hard break produces CRLF. Preserve typed spaces, omit unused
  right padding and copy selected tab gaps as spaces. Selecting either
  cell of a wide glyph includes the complete character once.
- Retain a selection after an unrelated redraw. Invalidate it if selected
  content changes or is evicted. Neither event updates the clipboard.
  Scroll back during reception and check that eviction moves a lost
  anchor to the oldest retained content.
- With tracking active, change the mouse destination from the tab menu.
  Check all panes, release of a previously sent press and reconnect.
  Shift modifies the host report. Local selection and right-click do
  not send a host event. Right-click alone never pastes.

## Highlight overlays

The [rule evaluator](../../src/TabTty.Core/TerminalHighlightRules.cs)
uses culture-invariant .NET regular expressions with optional case
folding. Check 100 rules, 4,096 UTF-16 units per pattern, 65,536 units
per logical line and 4,096 matches across rules per line. Zero-length
matches count toward the limit without coloring cells. Exceeding a line
limit discards its entire overlay. A 50 ms regex timeout suspends that
rule for the tab. Test [suspension and shared results](resources-and-validation.md)
in more than one pane and in a second tab using the same set.

Verify that an earlier matching rule wins. Selection covers search colors
and search covers highlighting. Clearing a layer reveals the underlying
colors. Copy and recording contain no overlay styles.
