# Tera Term 5.7.1 behavior reference

This comparison uses tag `v5.7.1`, commit `ae000ef`. For TabTty behavior
see [terminal operations](../specification/terminal-and-encodings.md),
[transport rules](../specification/transports-and-authentication.md)
and [recording formats](../specification/session-and-recording.md#recording-formats).

## Display and geometry

| Area | Tera Term reference | TabTty |
| --- | --- | --- |
| Identification | Shipped `TerminalID=VT100` and `TermType=xterm` | The advertised type defaults to `xterm`. Serial has no type negotiation. Device attributes are independent of that name. |
| Color | Maps RGB requests to the palette | Preserves SGR RGB, with fixed white and black defaults. |
| Width | Japanese, Chinese and Korean installer branches choose two cells for ambiguous characters and enable a two-cell emoji override. Other branches choose one cell and disable that override. | Ambiguous width defaults to one cell regardless of UI language. |
| Resize | Copies the smaller row width, which can discard cells on the right. | Reflows normal-screen soft wraps. The alternate screen retains a fixed grid. |
| Font and cursor | Installer defaults include MS Gothic and Terminal. The INI specifies a blinking block with an unfocused outline. | See [presentation and accessibility](../specification/terminal-and-encodings.md#presentation-and-accessibility). |

See the [pinned installer defaults](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/installer/teraterm.iss#L440),
[pinned cursor configuration](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/installer/release/TERATERM.INI#L168),
and [pinned width/combining logic](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/buffer.c#L2454).

## Serial and Telnet

The reference enables automatic serial reconnection by default. TabTty
keeps the selected COM name and uses explicit reconnect. For both clients
the serial BREAK default is 1,000 ms. Telnet BREAK is a protocol command.

The reference normally initiates Telnet negotiation on its configured
Telnet port. A TabTty Telnet profile negotiates on its selected port and
follows the peer's echo option by default. The Raw file starts at the
terminal payload boundary.

| Received wire representation | Terminal payload supplied to Raw |
| --- | --- |
| Non-BINARY `0D 00` | `0D` |
| `0D 0A` | `0D 0A` |
| Escaped data `FF FF` | `FF` |
| BINARY `0D 00` | `0D 00` |
| Telnet negotiation/commands | No payload bytes |

Local echo and sent commands have no Raw bytes. Text and Terminal consume
the payload through their respective decoding and display rules.

## Source index

- [Pinned release](https://github.com/TeraTermProject/teraterm/releases/tag/v5.7.1)
- [Shipped default configuration](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/installer/release/TERATERM.INI)
- [Terminal settings](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/menu/setup-additional-terminal.html)
- [Serial settings](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/menu/setup-additional-serialport.html)
- [VT responses, modes, and RGB handling](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/vtterm.c)
- [Buffer resizing and Unicode width](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/buffer.c)
- [Terminal control reference](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/about/ctrlseq.html)
- [Serial option lists and signal configuration](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/serial_pp.cpp)
- [Serial configuration and port opening](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/commlib.c)
- [BREAK and initial Telnet negotiation](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/vtwin.cpp)
- [Telnet options, TTYPE, NAWS, AYT, and BREAK](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/telnet.c)
- [Telnet receive payload and logging boundary](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/ttpcmn/ttcmn_buff.c)
- [Microsoft serial handshake choices](https://learn.microsoft.com/en-us/dotnet/api/system.io.ports.handshake)
- [Microsoft serial DCB controls](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-dcb)
- [RFC 1143 option negotiation](https://www.rfc-editor.org/rfc/rfc1143.html)
