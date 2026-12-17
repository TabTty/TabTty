# Terminal codec selection

[TerminalEncoding.cs](../../src/TabTty.Core/TerminalEncoding.cs) lists the 47
identifiers accepted by profiles. The [Rust terminal](../specification/native-terminal-core.md)
uses one conversion policy for display, Text recording and input. Each receive
source keeps independent state. See [terminal and encoding rules](../specification/terminal-and-encodings.md)
for malformed units, designations, strict transmit preflight and input modes.

| Encoding | Conversion |
| --- | --- |
| UTF-8 | Incremental decoding with maximal-subpart replacement and one leading signature check per source |
| Supported Windows and OEM code pages, KOI8-R and other supported ISO code pages | Strict Win32 conversion |
| ISO-8859-10, ISO-8859-11, ISO-8859-14 | Windows ICU |
| EUC-JP | Windows ICU `euc-jp-2007` for ASCII, SS2 kana and the two-byte repertoire. One well-formed SS3 unit produces one replacement character. |
| JIS | Windows ICU Japanese ISO-2022 version 3 for SO/SI kana or version 4 for eight-bit kana, chosen independently per direction. ICU selects Roman and Kanji designations. |

Reject unsupported identities, including ISO-8859-16. Report converter
initialization failures as operational failures. Preserve source state and
distinguish these failures from malformed input.

## Checks

Check all 256 decoding positions for each of the three ICU ISO encodings and
all 8,836 two-byte EUC-JP positions. Exercise JIS state across chunks, both
kana modes and transmit closure. Check every byte split, malformed input
followed by controls and rejected sends against the same unmodified encoder.
See [Windows ICU](https://learn.microsoft.com/en-us/windows/win32/intl/international-components-for-unicode--icu-).

## Changes to custom conversion

For new or changed custom processing, obtain a decision before implementation.
Describe the affected identifiers, exact mappings and state transitions,
limitations of permitted APIs, alternatives, maintenance costs and observable
acceptance cases. This applies to reuse of custom tables and state machines.
Coverage changes, near-equivalent substitutions, new dependencies and a
second implementation in C# require separate decisions.
