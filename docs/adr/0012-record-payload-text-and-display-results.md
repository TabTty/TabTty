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
| [Text](../specification/text-log-format.md) | Received characters in order. TAB, CR and LF pass through. Printable markers preserve other operations, including formatting. | Excluded |
| [Terminal](../specification/terminal-log-format.md) | Surviving unwritten normal-screen content and whole alternate-screen snapshots at exit or orderly stop. Each capture appends to the file. | Included when enabled |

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

## One conversion for each ordinary received character

After character set selection, the [Rust terminal](0007-complete-terminal-processing-in-rust.md)
encodes each ordinary received scalar in UTF-16 exactly once. Text and the
display take the same one or two code units into independently owned storage.
Extending a grapheme reuses its retained units. Terminal reads those units
from the edited rows. Enabling any combination of logs adds no conversions
of these scalars to UTF-16.

## One file encoding for Text and Terminal

The profile selects the [log file encoding](../specification/session-and-recording.md#log-file-encoding)
for both files. UTF-16 LE with a BOM is the default because the writer can
use the native payload directly. UTF-8 without an added BOM supports tools
that expect UTF-8 and reduces file size for ASCII-heavy output.

Rust delivers both bodies as UTF-16 LE without a preamble. The asynchronous
C# writer owns BOM handling and strict UTF-8 conversion. This keeps file
encoding work out of the ordered receive path and gives both logs one
handoff format. The [queue](../specification/resources-and-validation.md#internal-budgets)
still holds UTF-16 even when UTF-8 makes the file smaller.

Reopening a fixed name after a profile change risks mixing encodings.
An interrupted write can also leave a partial character. Checking the
signature, length and last character catches both cases for TabTty output
with bounded reads even on large files. Append opens every textual log with
read and write access, including new and empty files, so the same handle
can inspect and extend the file. Boundary checks give no assurance about
arbitrary bytes in the middle.
