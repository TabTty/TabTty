# Tera Term 5.7.1 communication encoding reference

The table lists the choices in Tera Term's `KanjiList`. TabTty's
[profile identifiers](../../src/TabTty.Core/TerminalEncoding.cs) cover
47 of the 48 identities. ISO-8859-16 is absent from TabTty. Its
[encoding providers](../specification/terminal-and-encodings.md#encoding-providers)
define the conversion and error handling for each direction.

## Reference inventory

The stable version's `KanjiList` and official encoding documentation describe
48 distinct encoding choices after duplicate entries and aliases are removed.

| Group | Encoding identities | Count |
| --- | --- | ---: |
| Unicode | UTF-8 | 1 |
| ISO-8859 | ISO-8859-1, -2, -3, -4, -5, -6, -7, -8, -9, -10, -11, -13, -14, -15, -16 | 15 |
| Japanese | Shift_JIS (CP932), EUC-JP, JIS | 3 |
| Korean and Chinese | KS5601 (CP949), GB2312 (CP936), Big5 (CP950) | 3 |
| OEM and Thai code pages | CP437, CP737, CP775, CP850, CP852, CP855, CP857, CP860, CP861, CP862, CP863, CP864, CP865, CP866, CP869, CP874 | 16 |
| Windows code pages | CP1250, CP1251, CP1252, CP1253, CP1254, CP1255, CP1256, CP1257, CP1258 | 9 |
| Other Cyrillic | KOI8-R | 1 |

Use code-page identity as well as the familiar label when establishing behavior.
For example, the reference's GB2312 selection uses CP936 and its KS5601 selection
uses CP949. Do not substitute other Chinese or Korean encodings based only on
similar display names.

`EUC` and `EUC-JP` name the same choice; `Windows-1251` and `CP1251` also identify
the same code page. Duplicate reference UI entries are not separate encodings.
The reference uses the same inventory for independently selectable receive and
transmit encodings.

## Japanese encoding controls

The Tera Term JIS settings select Kanji-IN (`ESC $ @` or `ESC $ B`) and
Kanji-OUT (`ESC ( B` or `ESC ( J`). Its shipped INI selects B for both,
with eight-bit kana in both directions. TabTty validates and stores
`kanjiIn` and `kanjiOut`. Windows ICU chooses the actual designations.
The separate `receiveKana` and `transmitKana` settings affect conversion.

Tera Term's EUC converter uses CP932/JIS/SJIS conversion paths. The same
encoding label does not establish identical handling of extensions or
malformed sequences. Neither UTF-16 LE nor UTF-16 BE appears in the
communication inventory.

## Primary references

- [Tera Term 5.7.1 release](https://github.com/TeraTermProject/teraterm/releases/tag/v5.7.1)
- [Encoding inventory in the 5.7.1 documentation](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/usage/character_encoding.html)
- [KanjiList in the 5.7.1 source](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/common/ttlib_charset.cpp)
- [Receive/transmit settings in the 5.7.1 source](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/coding_pp.cpp)
- [JIS settings in the 5.7.1 manual](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/menu/setup-additional-coding.html)
- [UTF-8m explanation in the 5.7.1 glossary](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/about/glossary.html)
- [Encoding output in the 5.7.1 source](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/common/makeoutputstring.cpp)
- [Current official encoding guide](https://teratermproject.github.io/manual/5/en/usage/character_encoding.html)
