# Research notes

Source observations are scoped to the cited versions. For TabTty behavior
use the [specification map](../specification/implementation-readiness.md).

## Terminal behavior

- [Character sets, saved cursors and local echo](terminal-character-sets.md)
- Tera Term [terminal and transport behavior](teraterm-behavior-baseline.md) and [encoding choices](teraterm-encoding-baseline.md)
- Grapheme handling in [Tera Term](teraterm-grapheme-reference.md) and [RLogin](rlogin-grapheme-reference.md)
- [Backspace and local echo](terminal-backspace-and-local-echo-reference.md) and [mouse routing](terminal-mouse-routing-reference.md)

## Comparison sources

| Subject | Source |
| --- | --- |
| Terminal type and VT behavior | [ncurses terminal-type compatibility](https://invisible-island.net/ncurses/ncurses.faq.html#xterm_generic) · [Microsoft VT reference](https://learn.microsoft.com/en-us/windows/console/console-virtual-terminal-sequences) · [Microsoft terminal parser](https://github.com/microsoft/terminal/blob/5f7dc283013152f89bfb76950515c33f45157ad7/src/terminal/parser/stateMachine.cpp) · [Microsoft output dispatch](https://github.com/microsoft/terminal/blob/5f7dc283013152f89bfb76950515c33f45157ad7/src/terminal/parser/OutputStateMachineEngine.cpp) · [Microsoft control dispatch](https://github.com/microsoft/terminal/blob/5f7dc283013152f89bfb76950515c33f45157ad7/src/terminal/adapter/adaptDispatch.cpp) |
| Control handling and keyboard | [Microsoft terminal BS/TAB/CR/LF and DEL output handling](https://github.com/microsoft/terminal/blob/main/src/terminal/parser/OutputStateMachineEngine.cpp) · [Microsoft terminal persistent escape-sequence parsing](https://github.com/microsoft/terminal/blob/main/src/terminal/parser/stateMachine.cpp) · [Tera Term default key map](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/installer/release/IBMKEYB.CNF) · [Tera Term keyboard handling](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/keyboard.c) |
| Resize, selection and paste | [Microsoft Terminal resize policies](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalCore/Terminal.cpp) · [Microsoft Terminal reflow](https://github.com/microsoft/terminal/blob/main/src/buffer/out/textBuffer.cpp) · [Microsoft terminal mouse selection](https://learn.microsoft.com/en-us/windows/terminal/tips-and-tricks#virtual-terminal-and-wsl-mouse-support) · [Microsoft copy action](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/actions#copy) · [Microsoft terminal selection specification](https://github.com/microsoft/terminal/blob/main/doc/specs/%234993%20-%20Keyboard%20Selection/Keyboard-Selection.md#grapheme-clusters) |
| Paste framing and review | [xterm paste-framing limitations](https://invisible-island.net/xterm/xterm-paste64.html) · [Microsoft Terminal paste confirmation](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalApp/TerminalPage.cpp) · [Microsoft conhost paste payload handling](https://github.com/microsoft/terminal/blob/main/src/interactivity/win32/Clipboard.cpp) |
| Terminal comparison sources | [Tera Term 5.7.1 encoding list](https://raw.githubusercontent.com/TeraTermProject/teraterm/v5.7.1/teraterm/common/ttlib_charset.cpp) · [Tera Term 5.7.1 shipped settings](https://raw.githubusercontent.com/TeraTermProject/teraterm/v5.7.1/installer/release/TERATERM.INI) · [Tera Term encoding settings manual](https://teratermproject.github.io/manual/5/en/menu/setup-additional-coding.html) · [Tera Term 5.7.1 transmit conversion](https://raw.githubusercontent.com/TeraTermProject/teraterm/v5.7.1/teraterm/common/makeoutputstring.cpp) · [Tera Term 5.7.1 receive conversion](https://raw.githubusercontent.com/TeraTermProject/teraterm/v5.7.1/teraterm/teraterm/charset.cpp) · [Tera Term 5.7.1 JIS/SJIS conversion](https://raw.githubusercontent.com/TeraTermProject/teraterm/v5.7.1/teraterm/common/codeconv_mb.cpp) |

## File transfer

- [OpenSSH 9.0 release notes](https://www.openssh.org/txt/release-9.0)
- [OpenBSD scp manual](https://man.openbsd.org/scp#CAVEATS)
- [OpenBSD sshd_config, MaxSessions](https://man.openbsd.org/sshd_config#MaxSessions)
- [OpenSSH SFTP directory listing](https://github.com/openssh/openssh-portable/blob/V_10_2_P1/sftp-server.c#L1086-L1107)
- [Tera Term 5 File menu](https://teratermproject.github.io/manual/5/en/menu/file.html)
- [Tera Term 5.7.1 SCP dialog](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/ttssh2/ttxssh/ttxssh.c#L3493-L3567)
- [RLogin manual, section 4.9](https://kmiya-culti.github.io/RLogin/index.html#SFTPWIND)
- [RLogin 2.31.9 charset selection when opening SFTP](https://github.com/kmiya-culti/RLogin/blob/66506599f3baa9f1e916b1268a8a659738dbb30a/RLogin/ssh.cpp#L2753-L2759)
- [RLogin 2.31.9 bidirectional filename conversion](https://github.com/kmiya-culti/RLogin/blob/66506599f3baa9f1e916b1268a8a659738dbb30a/RLogin/SFtp.h#L443-L445)
- [RLogin 2.31.9 server entry defaults](https://github.com/kmiya-culti/RLogin/blob/66506599f3baa9f1e916b1268a8a659738dbb30a/RLogin/Data.cpp#L5835-L5844)

## Assistant interoperability

[Protocol and local inference sources](ai-terminal-collaboration-research.md)

A November 19 App Server check used Codex with a local stdio bridge.
The `never` approval policy blocked the session list call. With
`on-request`, the test client approved the named read tools on a
disposable connection. The assistant listed and read the shared screen.
See the [assistant checks](../specification/ai-collaboration-validation.md)
for the required observations.
