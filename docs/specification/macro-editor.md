# Editing TabTty macros in VS Code

The [VS Code extension](../../vscode/tabtty-macro) supports standalone macros
and shared constants in a local desktop window on Windows 11 x64.
See the [language reference](../drafts/macro-language.md) and
[completion measurements](../drafts/macro-completion-latency.md).

## Building the extension

From the repository root in the [Windows build environment](implementation-readiness.md#build-on-windows),
run `./eng/Publish-MacroExtension.ps1`. For a named VSIX, pass a new
directory path such as `-OutputDirectory ./artifacts/tabtty-macro-0.1.0`.
The script appends `.vsix` to the directory path for the archive.
It takes the distribution version from [package.json](../../vscode/tabtty-macro/package.json).
The macro source directive is `#tttym 1`.

The [packaging script](../../eng/Publish-MacroExtension.ps1) publishes the
self-contained analysis server and verifies its native bundle. Check both
`extension.vsixmanifest` and `extension/package.json` in the resulting
archive. The version must match the source package. Exercise the bundled
analysis server with English and Japanese editor requests.

## Editing behavior

| Feature | Behavior |
| --- | --- |
| Distribution | Use the `.vsix` built with the corresponding TabTty ZIP. Follow the [installation steps](../../vscode/tabtty-macro/README.md) in VS Code. |
| Completion | Suggest built-in function names and show their parameter signatures. Also suggest variables in scope, helper functions from the same macro, and members of explicitly declared shared macro constants files. |
| Execution | Editing and completion work with TabTty closed. Authors save the macro and run it from TabTty or by double-clicking the file when TabTty is its Windows default app. The extension has no Run command. |
| Live diagnostics | Report syntax errors, unknown names and argument type errors at the relevant source location as the author edits. At an unfinished call such as `WaitPrompt(`, keep signature help available. For `WaitPrompt("Ready>")`, explain that the argument must be a `WaitPattern`. |
| Shared constants while editing | For a declared constants file open in the same VS Code window, use its current text, including unsaved edits. Otherwise read the saved file if it is local and the workspace is trusted. For a path that may require network access, use the document text after the author explicitly opens it. These editing rules apply to completion and diagnostics. TabTty reads the saved files at launch. |
| Standalone editing | The VSIX provides editing support on a PC without TabTty installed. It includes the parser built from the same source as TabTty and the corresponding function and type definitions. See [the shared parser decision](../adr/0010-share-macro-parser-with-vs-code.md). |
| Editing a shared constants file | Recognize `.tttyc` automatically. Authors can select the TabTty shared constants language mode for other filenames. Even with no macro open, highlight declarations and report type errors at their source, such as assigning `"5000"` to a `long`. |
| Unavailable shared constants | Report the reason once on the affected `#constants` directive. Mark a missing local file as an error at its path. For a file that may require network access, prompt the author there to open it explicitly. While the file is unavailable, suppress unknown-member errors for that alias at its use sites. |
| Go to Definition | From a variable or a same-file helper function, navigate to its declaration in the macro. From a shared constant such as `Common.TimeoutMs`, navigate to that member’s declaration in the constants file. Resolve the target against the same text used for completion, including unsaved edits in the same VS Code window. |
| Version directive completion | In a `.tttym` file missing its version directive, offer `#tttym 1` on manual completion or typing `#` at a valid position before the body, even when the body already exists. Insert the directive and a line break. See [version directive completion](#version-directive-completion). |
| Unsupported language version | If the macro declares a version the extension does not support, show one diagnostic on the directive identifying the supported version. Keep text editing and basic syntax highlighting available. Suspend type checking and function completion for that file. |
| Fixing a string passed to WaitPrompt | For a call such as `WaitPrompt("Ready>")`, offer two quick fixes on the string argument. The author chooses whether to wrap it in `Literal(...)` to match the text literally or `Regex(...)` to interpret it as a regular expression. Apply the selected edit only. |
| Hover information | For a built-in function, show its parameters, return type and a short usage note. For example, explain that `WaitPrompt` can match a line before its ending arrives and that its timeout is in milliseconds. For a variable or shared constant, show its name and type. For a same-file helper function, show its declared parameters and return type. |
| Display language | Use the VS Code display language for diagnostics, action labels, quick fixes and function descriptions. Use Japanese for a Japanese UI and English for English or other UI languages. Keep macro identifiers and type names in their source spelling. |
| Supported editing environments | Support desktop VS Code on Windows 11 x64 in a local window. Verify opening a macro on its own, opening its folder, and explicitly opening a declared constants file on a Windows network share. |
| Offline installation and first use | On a supported PC with desktop VS Code already installed, the author can transfer the VSIX to the PC and install it offline. Bundle all additional components needed for local editing in the VSIX. Verify that completion, diagnostics and Go to Definition work on first use without installing a separate runtime or downloading anything. |
| Workspace Trust and local constants | Use a declared local constants file for completion, diagnostics and Go to Definition if the author has it open in the same window or the macro's workspace is trusted. Only when the file is unopened and the workspace is untrusted, show one message on the `#constants` directive asking the author to open the file. Opening it enables these features immediately, including in Restricted Mode. Open network files explicitly in either mode. |

For an unknown member, the editor underlines the full member name. The
[member and index diagnostic examples](../drafts/macro-language.md#source-positions-for-member-and-index-access)
give the matching positions for editing, launch checks and runtime failures.

## Basic syntax highlighting for strings

The VS Code TextMate grammar follows the [macro string forms](../drafts/macro-language.md#strings).
In the text of an ordinary string (`"` or `$"`), a physical line ending ends
the string highlighting if the closing quote is missing. In verbatim text
(`@"`, `$@"` or `@$"`), keep highlighting across lines until the closing
quote or end of file. A doubled quote in verbatim text represents one
literal quote.

Inside an interpolation, highlight the expression as ordinary macro code,
including across line breaks. The matching `}` resumes the enclosing
string's text. Braces in nested strings or comments belong to those strings
or comments. In interpolated text, `{{` and `}}` stay in the text. Apply
the same highlighting rules in `.tttyc` so a mistyped interpolation ends
at the correct quote. The shared constants parser still reports the
forbidden interpolation. Basic highlighting also remains available for an
unsupported macro version in the editor.

Check the token scopes over source ranges with the grammar shipped in the VSIX.
Use the same source examples to check the shared parser's diagnostics.

| Source in the editor | Expected scopes and diagnostics |
| --- | --- |
| Write `var label = $"marker={Length("/*")}";` followed by `Sleep(0);` on the next line. Repeat with `"//"` inside the call. | The quoted argument is a string inside the expression. The following statement has its usual code scopes. Both macros pass source checking. |
| Split `var text = $"value={1 + 2} units";` immediately before `2`. | The second line starts with a number in the expression. The space and `units` are string text. The macro passes source checking. |
| Leave a quote open at the end of a line of ordinary or ordinary interpolated text. Then try a verbatim string spanning two lines, including both spellings of the interpolated verbatim prefix. | In the ordinary forms the next line starts as code and the parser reports the invalid newline. In the verbatim forms the next line starts as string text. |
| In a `.tttyc` file write `string Label = $"{{value}} {Length("/*")}";` followed by `long Next = 2;`. | The doubled braces are literal text and the inner quoted argument has string scope. The next declaration has ordinary declaration scopes. The constants parser reports interpolation in `Label`. |

## Signature help and quick fixes for call arguments

Use the shared parser's call and argument structure at the cursor. Inside a nested call, show its signature. After its closing parenthesis,
return to the enclosing call when the cursor is still within its arguments.
A comma separating list elements keeps the same argument active in that
enclosing call. A comma separating call arguments advances signature help as
soon as it is typed, even while the next argument is empty.

Inside a [string interpolation](../drafts/macro-language.md#strings), use the innermost
call whose opening parenthesis and argument separators can be identified at
the cursor. Show its signature while the embedded expression and outer string
are still open. In the text portion, literal commas and escaped braces
(`{{` and `}}`) leave the enclosing call's argument active. Launch still
requires the complete expression and string.

Offer the two quick fixes when the first argument to `WaitPrompt`
requires a `WaitPattern` and the parser and type checker identify a complete
expression of type `string` there. Wrap that entire expression, preserving
its text and the rest of the call. An unfinished expression or an error in
the timeout argument alone does not qualify for these fixes.

During editor analysis, the parser records the argument's source range and
the type checker determines whether the diagnostic qualifies for the two
fixes. Return the replacement range on that diagnostic, separately from the
location used to display the error. The extension uses the range from the
same document version to wrap the original text in the author's choice of
`Literal(...)` or `Regex(...)` and supplies the localized action labels.

| Editor action | Expected result |
| --- | --- |
| In `WaitAnyPrompt([first: Literal("A"), second: Literal("B")], 1000)`, place the cursor in `"B"`, then between the two alternatives. | Inside `"B"`, show the signature of `Literal`. Between alternatives, keep the first argument of `WaitAnyPrompt` active. |
| While typing the same call, type the comma after `]` and pause before entering the timeout. | Show the two-argument overload with `timeoutMs` active. It stays active while entering `1000`. |
| With a numeric `n` in scope, type `WriteLine($"{{n}}, {FormatNumber(n,` and pause after the last comma. | In the literal text, signature help stays on the first argument of `WriteLine`. At the last comma it shows `FormatNumber` with its second parameter, `format`, active, before the author types the rest of the expression or closes the string. |
| In `WaitPrompt("ready" + ">", 1000)`, choose each fix in turn. | The literal fix produces `WaitPrompt(Literal("ready" + ">"), 1000)`. The regex fix wraps the same expression in `Regex(...)`. Both preserve the timeout. |
| Request fixes while the first argument ends in an unfinished `+`, or for the timeout in `WaitPrompt(Literal("ready"), "1000")`. | Neither case offers a pattern-wrapping edit. |

## Version directive completion

Use the same directive spelling for launch validation, the editor's version
diagnostic and completion. After leading whitespace and complete comments,
read `#tttym`, one ASCII space, and a nonempty decimal version number on
the same line. Use ASCII digits with no leading zero except for `0` itself.
The number ends immediately at CR, LF, CRLF or end of file. Only version
`1` is supported for execution. A well-formed leading declaration of any
other version, including `0`, is unsupported. Report the supported
version once, keep basic highlighting, and suspend type checking and function
completion. A malformed declaration has a syntax diagnostic and does not
activate the unsupported-version editing restrictions.

Use the current document for completion. A valid insertion position is outside
comments, with only whitespace and complete comments before it. This includes
the start of an empty file, a position within leading whitespace and the start
of the first body token. When the author has already typed `#` at such a
position, replace that character only. Otherwise insert at the cursor.
Preserve the surrounding text and place the cursor after the inserted line
break. On a line already containing an unfinished or malformed version
declaration such as `#tttym` or `# tttym 2`, omit the insertion suggestion so
the author can correct that line in place. The suggestion remains available
on a separate blank line before it. Accepting it there preserves the original
line. A well-formed version directive anywhere in the document suppresses
insertion of a second one. Only a declaration in the leading position selects
the file's version.

| Editor action | Expected result |
| --- | --- |
| In a file containing only `Sleep(0);`, invoke completion immediately before the `S` and select `#tttym 1`. | The first line is `#tttym 1`. The second line still contains `Sleep(0);`, with the cursor at its start. |
| Type `#` after `/* memo */ ` at the start of the file and accept the suggestion. | The line becomes `/* memo */ #tttym 1`, followed by a line break. The comment and space are preserved. |
| Invoke completion at the end of `// memo`, then immediately after its line ending. Repeat with CR, LF and CRLF. | The suggestion is absent inside the comment and available at the start of the next line for all three endings. |
| Invoke completion on a blank line before an existing `#tttym 1`. Repeat with `#tttym 2`. | Neither document offers a second version directive. The unsupported version keeps the unsupported-version diagnostic. |
| Compare `#tttym 2` and `#tttym 0` with `# tttym 2`, `#tttym 01`, `#tttym 1D`, `#tttym 1.0` and `#tttym 2 // memo`. Also split `#tttym` and `2` across two lines. | Only the first two declarations trigger the unsupported-version diagnostic. The others have a directive syntax error. Launch rejects all of these files. |
| Invoke completion at the start of a malformed `# tttym 2` line, then on a blank line immediately before it. | The malformed line has no insertion suggestion. On the separate blank line, accepting the suggestion inserts `#tttym 1` and leaves the malformed line available to edit. |

## Shared constants files during editing

For each editor analysis, resolve the complete `#constants` declarations
recognized by the shared parser in the leading declaration section. A later
unfinished statement leaves those declarations available for completion.
An incomplete directive, or one after an ordinary statement, does not trigger
a file read or a request to open its path. Report the syntax error at the
misplaced directive.

When editing a `#tttym 1` file, report a malformed or unknown directive in
the leading declaration section and resume parsing after that line. A lone
`#` or an unfinished alias leaves the next line available to the parser.
Use the shared lexer's tokens so that text inside a multiline comment or
string stays part of that comment or string. The first statement or function
ends the declaration section. At launch, a malformed or unknown directive
is still a source error.

Group aliases by the [normalized absolute path used at launch](../drafts/macro-specification.md#capturing-declared-constants).
Preserve case distinctions in case-sensitive directories. Within one analysis,
obtain and parse each distinct file's text once under the workspace trust rules. Count
each alias as a declaration and each file's definitions once. Use the same
version for every alias of that file. If the open constants document changes
before the results are published, discard the stale results and analyze the
new text for all its aliases.

| Editor scenario | Expected result |
| --- | --- |
| Declare `A` from `shared.tttyc` and `B` from `./shared.tttyc`, with 2,049 definitions in the shared file. | Both aliases resolve. This uses two declarations, one file and 2,049 definitions. If the aliases instead refer to distinct files with 2,049 definitions each, their combined count exceeds the 4,096-definition limit. |
| While analysis is pending, rename a constant in that open file without saving it. | The next completion and diagnostic results use the new name for both aliases. A late result cannot restore the old name for either alias. |
| Put `#constants Broken ;`, `#`, or `#note` above a valid `#constants Good "good.tttyc"` declaration, then type `Sleep(Good.` with that constants file open. | The faulty directive has a diagnostic. Signature help identifies `Sleep` and completion offers the members from the open file for `Good`. |
| Complete a leading declaration for `A`, then request completion in the unfinished call `Sleep(A.`. Separately, place `#constants B "other.tttyc"` after a complete statement. | In the first case, completion still offers members of `A`. In the second, the editor marks the misplaced directive and neither reads `other.tttyc` nor asks the author to open it. |

## Hover and Go to Definition at an identifier

The shared parser and type checker resolve the identifier at the cursor in
the current document. Hover and Go to Definition use that same result.
For a built-in member, hover shows the value type and
the owning type with the member name. For example, `match.Index` on a
`WaitMatch` shows `long WaitMatch.Index`. Go to Definition offers a target
only when the resolved name has a source declaration. This keeps the cursor
on `Index` even if the macro also declares a local variable named `Index`.

On a declaration name, hover shows that declaration's information and Go to
Definition leaves the cursor in place. An identifier in a string interpolation
expression resolves in its enclosing scope. The same spelling in literal
text or a comment provides neither a hover nor a definition target.

## Navigating qualified shared constants

In a reference such as `Common.TimeoutMs`, Go to Definition on `Common`
selects the alias name in the macro's `#constants Common` declaration. On
`TimeoutMs`, it goes to the member's declaration in the selected constants
file. Hover on the member shows that constant's name and type. Resolve these
tokens with the shared parser so that whitespace, comments and line breaks
around the dot preserve the reference.

After a declared alias and its dot, offer only members from that alias's file.
If the file is unavailable, the member list is empty and the reason appears
on the directive. A qualified member with no resolved
definition has no hover or definition target. A local variable of the same
name remains available at its own unqualified uses.

| Editor scenario | Expected result |
| --- | --- |
| Declare `Common` from `shared.tttyc`, which defines `long TimeoutMs`. Also declare a local `string TimeoutMs`. Use `Sleep(Common /* ms */ . TimeoutMs);` and repeat with a line break before the dot. | Go to Definition on `Common` reaches its alias declaration in the macro. On the member, it reaches `TimeoutMs` in the constants file and hover shows `long TimeoutMs`. On an unqualified use of the local, hover shows `string TimeoutMs`. |
| Make the constants file unavailable and request completion after `Common.`, then hover or request Go to Definition on `TimeoutMs` in `Common.TimeoutMs`. | The completion list is empty and neither member operation resolves to the local variable. The alias still leads to the macro's directive, which explains why the file is unavailable. |

## Variable scope while editing incomplete macros

Completion, hover and Go to Definition use the same declarations and lexical
scopes from the current unsaved text. The [shared macro language implementation](../adr/0010-share-macro-parser-with-vs-code.md)
determines where a name is visible. A later unfinished statement preserves the
type and source location of an earlier declaration whose initializer can be
checked. Recompute those facts when the author edits that declaration.

If the declaration's name, position and enclosing scope are clear, completion
and Go to Definition at later uses can identify it even with a missing or
unfinished initializer. Completion and hover show the explicit type when
present. For `var`, show the type inferred from the whole initializer once
it can be checked in the current document. Until then, show that the type is
undetermined, including when the first operand already has a known type.
Keep the initializer diagnostic and exclude the new variable from completion
in its own initializer. TabTty still checks the complete program before a
macro can run.

During editing, the parser uses the enclosing statement's grammar to
recover from a syntax error. When a `for` condition is unfinished but the
initializer and the extent of the loop body are clear, the variable declared
in the initializer remains visible in the body. Its scope ends at the loop's
closing brace. A name written as a declaration in the condition slot
introduces no variable. The two semicolons inside the header separate its
clauses, so recovery continues to recognize declarations after the loop.

If a declaration is missing its final semicolon and the next tokens
unambiguously start another declaration in the same scope, report the
missing semicolon and resume parsing at the second declaration. A line
break can also occur inside a valid initializer. In that case, continue
parsing the expression across the line break.

| Editor scenario | Expected through the VS Code extension |
| --- | --- |
| Declare `var ratio = 1 + 0.5;`, use `ratio`, then start an unfinished `WaitPrompt(` | At the use, hover shows `double` and Go to Definition reaches the declaration. Changing `0.5` to `2` in the unsaved text changes the hover to `long` while the call remains unfinished. |
| Declare `var n = -1D;`, use `n` in `double copy = n;`, then start an unfinished `Sleep(` later in the file. Change the initializer to `1D +`, leaving the semicolon in place. | Before the edit, completion and hover at the use report `double`. After the edit they identify `n` with an undetermined type. Completing the initializer as `1D + 2` restores `double` while `Sleep(` remains unfinished. |
| Write `long retries = ;` followed by `Sleep(retries);`, then change `long` to `var` | At the later use, completion and Go to Definition identify `retries` in both versions. Hover changes from `long` to an undetermined type. The initializer diagnostic remains until the author supplies the expression. |
| Complete a `catch (MacroError err)` block, then start an unfinished call after its closing brace | Inside the handler, completion offers `err` and Go to Definition reaches its declaration. After the handler, that declaration is unavailable to completion, hover and Go to Definition. |
| Write `for (var i = 0; i < ; i++) { Sleep(i); }` followed by `long i = 9; Sleep(i);`. | The incomplete condition has a diagnostic. At each use, completion and hover identify the corresponding `long i`. Go to Definition leads to the initializer inside the loop and to the later declaration outside it. |
| Write `for (; long phantom = 7;) {}` followed by `long actual = 10; Sleep(actual); Sleep(phantom);`. | The condition has a diagnostic. After the loop, completion offers `actual` and its use resolves to its declaration. `phantom` has no completion entry, hover information or definition target. |
| On successive lines, write `long first = 1`, `long second = 2;` and `Sleep(second);`. Then replace the second line with `+ 2;` and the third with `Sleep(first);`. | In the first draft, the missing semicolon has a diagnostic and the use of `second` resolves to its declaration. The revised draft is valid and the use of `first` resolves to the declaration with the multiline initializer. |
