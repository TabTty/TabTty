---
status: accepted
---

# Record received bytes, received text and display results separately

A byte trace must preserve even invalid sequences. A readable receive log
must show how the peer edited the screen. A display transcript must preserve
the result of those edits. TabTty therefore offers three independently
selectable formats, each with its own file in the same recording part.

| Format | Source and representation | Local echo |
| --- | --- | --- |
| [Raw](../specification/session-and-recording.md#receive-and-display-operations) | Exact terminal payload after protocol processing and before decoding, in receive order | Excluded |
| [Text](../specification/text-log-format.md) | Decoded receive stream in UTF-8 without an added BOM. TAB, CR and LF pass through. Printable markers preserve other operations, including formatting. | Excluded |
| [Terminal](../specification/terminal-log-format.md) | Append-only UTF-16 LE with a BOM on an empty file. Capture surviving unwritten normal-screen content and whole alternate-screen snapshots at exit or orderly stop. | Included when enabled |

For example, if the peer sends `AB`, Backspace, `C` and LF to a blank screen,
Raw preserves `41 42 08 43 0A`, Text records `AB!![[BS]]!!C` and LF, and
Terminal records `AC` and LF. The example assumes no intervening capture.

Text takes each eligible received character from the terminal interpreter
before editing. Reconstructing it from rows would lose overwritten text.
Repeating interpretation in a second terminal would duplicate retained
state and could miss character set changes made by local echo. Text omits
the echo itself and uses the resulting character set for later reception.

The [Rust session](0006-order-session-operations-in-rust.md) orders reception
and cutoffs and produces all three outputs. Rust validates one recording
interval for all selected formats. Raw and Text use byte eligibility.
Terminal uses the time of the display edit on the normal screen and the
contents of the alternate screen at capture. C# owns part preparation,
writer admission, file I/O and [failure handling](../specification/session-and-recording.md#writers-and-failures).
