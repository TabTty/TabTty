# Terminal character sets, saved cursors and local echo

These references explain the choices in the [terminal contract](../specification/terminal-and-encodings.md#terminal-character-sets-and-saved-cursors).
The implementation comparisons below are source readings.

## What a save contains

[ECMA-35](https://ecma-international.org/wp-content/uploads/ECMA-35_6th_edition_december_1994.pdf#page=24)
distinguishes assigning a character set to a G-set from selecting the G-set
for use. Saving only the active selection loses information. If G1 changes
while G0 is active, a later SO can produce a different character.

The VT510 manual describes [DECSC](https://vt100.net/mirror/mds-199909/cd3/term/vt510rmb.pdf#page=239)
and ties the [cursor information report](https://vt100.net/mirror/mds-199909/cd3/term/vt510rmb.pdf#page=154)
to the saved state. This supports saving designations and selection alongside
position, rendition, origin and wrap. Its [SCO cursor commands](https://vt100.net/mirror/mds-199909/cd3/term/vt510rmb.pdf#page=313)
give CSI s/u the corresponding save/restore semantics within the current
page. [DECSTR](https://vt100.net/mirror/mds-199909/cd3/term/vt510rmb.pdf#page=270)
resets character sets and the saved cursor.

## Screen switching

xterm [indexes the save by screen buffer](https://github.com/ThomasDickey/xterm-snapshots/blob/master/cursor.c#L394-L417).
Its [mode 1049 handler](https://github.com/ThomasDickey/xterm-snapshots/blob/master/charproc.c#L7451-L7487)
saves before entering the alternate buffer and restores after returning.
It also requests a clear on repeated entry. The [xterm.js buffer switch](https://github.com/xtermjs/xterm.js/blob/master/src/common/buffer/BufferSet.ts#L94-L104)
returns immediately if the alternate buffer is already active. TabTty keeps
the save operation on repeated entry and preserves the visible contents.

## Local echo

[ECMA-48 section 7.2.15](https://ecma-international.org/wp-content/uploads/ECMA-48_5th_edition_june_1991.pdf#page=38)
describes whether locally entered data reaches the display. It leaves
the internal parser arrangement open. [xterm](https://github.com/ThomasDickey/xterm-snapshots/blob/master/charproc.c#L9167-L9170)
passes echoed characters to its parser. [Tera Term](https://github.com/TeraTermProject/teraterm/blob/v5.7.2/teraterm/ttpcmn/ttcmn_buff.c#L450-L509)
places echoed input in the input buffer. These examples support letting
completed echo operations affect the terminal. TabTty keeps partial sequences
separate so an echoed character cannot complete a peer's unfinished command.
