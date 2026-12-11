# Specify terminal automation macros

Status: design interview opened on 2026-11-12; Q1-Q77 are accepted as amended,
including all Q60-Q77 recommendations accepted on 2026-11-14. The user explicitly
requested the [consolidated specification draft](macro-specification.md) under
Q69. Its routine language/API/budget details and primary testing seam were
confirmed in final review on 2026-11-14; Q70-Q77 are incorporated.
Q59 was accepted after its
credential-reference copy operation was explained. The user additionally asks
for easier use of the password configured in the connection profile, without
manually authoring its reference. The final clarification makes the profile's
configured saved-password reference authoritative, regardless of authentication
success, failure or the method actually used. It does not request retention of
the actual transmitted or manually corrected value. Q60-Q61 accept convenient
password-send operations and current-value retrieval using that fixed reference.
Q36 selects only long and double; Q47-Q48 now settle conversions
and arithmetic. Q39 permits author-selectable dialog text input, and the
Write/WriteLine analogy for Q45 is confirmed. The original interview is
complete. This work authorizes specification and documentation only, with no implementation or
prototype. Preserve the initial-release exclusion of macros until explicitly
amended. The [current macro language](macro-language.md#session-paths-input-waits-and-window)
uses vault entry names for password lookup. This file preserves interview history; the
[published body](macro-github-issue.md) follows the invoked to-spec template.
[GitHub issue #3](https://github.com/TabTty/TabTty/issues/3) was published with
ready-for-agent on 2026-11-14; its body and label were verified.

The [shared macro constants follow-up](#shared-macro-constants-follow-up)
records subsequent decisions about external definitions.

On 2026-11-21 the source metadata contract superseded Q38's extension member.
The [current source identity contract](macro-specification.md#loading-launch-and-source-identity)
defines which suffix `BaseName` removes and preserves names such as `.macro`
whose only dot is the first character.

## Confirmed request

- Connect using a connection-profile file. Use the application's configured
  vault as the only vault selection, not as an overridable default. The Q5-Q6
  answer supersedes the original request for an optional macro-selected vault
  file; do not add a per-macro vault path or multiple-vault execution model.
- Do not automatically register a profile merely because a macro uses it.
- Add a vault-management action that copies a complete non-secret macro
  credential reference for external-editor authoring (Q59). Resolve exact
  vaultId/entryId/kind, never display names; the copy contains no password.
- Provide convenient use of the connection profile's configured saved-password
  reference, as clarified after Q59. Binding does not depend on authentication
  success or whether that password was actually used; a failed password attempt
  or success through another method does not select a different default. Manual
  corrections and keyboard-interactive responses do not replace the profile's
  reference. The request does not extend transient authentication-secret lifetime
  or expose ordinary password strings. Exact call syntax, reference capture and
  retrieval/failure behavior follow Q60-Q61.
- Provide basic control flow including `if`, `for`, `foreach`, and `while`.
  Use a defined C#-style language with explicitly supported operations and
  omitted type names/casts where inference is possible. Prefer fixing each
  variable's type from its initialization expression: `var x = 1` is an integer
  variable and `x = "done"` is an error. Dynamic reassignment is a fallback only
  if a later concrete technical assessment warrants reconsideration. Do not
  silently select it. Full C#, Roslyn scripting, unrestricted .NET access and
  JavaScript coercion are not selected. String-to-number conversion is explicit
  and conditions require Boolean values (Q24).
- The numeric types are signed 64-bit `long` and `double` only; there is no
  macro `int` type (Q36). Integer initializers therefore infer `long`. Permit
  implicit long-to-double assignment/mixed expressions, accepting possible
  rounding of large integers. Double-to-long conversion is explicit, truncates
  toward zero and rejects range overflow/NaN/infinity (Q47). Long/long division
  truncates toward zero. Integer overflow, division by zero and non-finite
  double results are errors, without wrapping or NaN/infinity propagation (Q48).
- Before side effects, check the whole loaded macro for statically knowable
  syntax/type/unsupported-operation errors (Q35). Runtime input/value errors
  still require runtime handling. Lists have a fixed element type; infer it
  when possible and require a type when an empty initializer supplies none
  (Q37). A general object/dynamic escape hatch is outside this scope.
- Support named helper functions in the same macro file with explicit parameter
  and return types and inferred locals. Defer user classes, lambdas, recursion,
  external source imports and user-created threads/tasks (Q50).
- Support try/catch for recoverable operation/value errors, including finite
  wait timeouts and input conversion failures; defer finally. User Stop,
  disconnect and alternate-screen termination cannot be caught to continue.
  Recording/history pauses retain their coordinated recovery rules; no implicit
  retry or replay is added (Q51).
- Include window minimization and restoration. Target the current window
  hosting the run's tab; restore the state before minimization and do nothing
  when it is not minimized. Focus/dialog/race details remain open.
- Provide a timed wait with its duration specified in milliseconds. Its
  validation bounds remain open; the run must remain stoppable during the wait.
- Provide local and UTC date/time, explicit formatting and elapsed time
  independent of wall-clock adjustments. Exact function/format syntax is open.
- Support external editing and in-app/file-activation launch of `.tttym` files.
  Accept UTF-8 with/without BOM and BOM-marked UTF-16LE/BE and UTF-32LE/BE.
  No-BOM source is strict UTF-8. Reject invalid sequences without repairing
  source text or guessing legacy encodings (Q25).
- Expose non-secret invocation arguments as an ordered string list, with
  explicit conversion by the macro. In-app and attended command-line launch
  support arguments; ordinary file double-click provides an empty list (Q56).
  Exact CLI/activation framing, quoting and bounds remain open.
- The macro requests its one connection explicitly. Relative profile paths
  initially use the macro's directory. A per-run base-directory setting replaces
  that base; a relative setting resolves against its current value, and reset
  restores the original macro directory. Do not change the process working
  directory, other runs or profile-relative logging paths (Q26).
- Expose the loaded macro's full path, filename including extension, basename
  without the final extension and extension including its dot. Capture these
  at run start; base-directory changes/external renames do not change them
  (Q38). Exact API names remain formal-contract work.
- Provide macro dialogs with OK, OK/Cancel, Yes/No and Yes/No/Cancel buttons;
  let the author enable or disable ordinary single-line text input independently
  of the button set (Q39 amended). Distinguish empty accepted text, cancellation
  and each button result. Closing/Esc is cancellation, never affirmation.
  Text input is not a secret-input API (Q40). Return the selected button and
  whether text is present; only input-enabled, non-cancel answers have text.
  Default to Cancel when offered, otherwise No for Yes/No, otherwise OK (Q52).
- Macro dialogs wait only for their originating run, identify it and leave
  other tabs/windows and Stop usable. Stop closes the dialog without returning
  a normal answer. Restore a minimized host when user action is needed without
  promising foreground focus. An answer does not clear other pause reasons
  (Q41). An outstanding dialog follows a moved tab without losing its input or
  decision state. Closing/stopping the run cancels it. Defer macro-requested
  minimization while the target window has a pending user-action dialog; user
  window controls and Stop remain available. Reevaluate the current host before
  executing a deferred request (Q53).
- Support variables holding strings and composition of strings from variables.
  Select ordinary escaped, verbatim, interpolated and interpolated-verbatim
  C#-style strings; defer raw triple-quoted forms and implicit numeric/string
  mixing. Exact escapes/format rules remain contract work (Q49).
- Support waiting for literal text or a regular expression and sending text.
  Match received textual responses/prompts, including prompts without a newline,
  independently of the visible screen and logs. Full-screen application state
  recognition is deferred (Q9 accepted after its earlier hold).
  Q27 selects completed-line waits and prompt waits including unfinished lines.
  Matches may cover less than a line; one line is the maximum span, not a
  whole-line-equality requirement. Q28 treats CRLF as one delimiter and LF or
  lone CR as delimiters, removes whole terminal sequences and other controls
  including backspace, and preserves TAB as the received tab character. Match
  text excludes delimiters. No edited-screen reconstruction is promised.
- Stop the macro upon observed entry into the alternate screen, including early
  connection output and paused/dialog states. Cancel unsent macro work and
  pending macro dialogs, but leave a healthy connection, display, recording and
  remote program running. Do not send Ctrl+C/quit or resume when the normal
  screen returns (Q46). This does not detect every full-screen program operating
  in the normal screen.
- Preserve receive history from connection startup and between waits, consume
  matches through their end, and retain following text. Offer an explicit
  receive boundary before a send. On history exhaustion, notify the user and
  offer Continue or End. Q42 accepts requesting macro pause, notifying once per
  unresolved incident, and retaining a bounded recent tail with explicit loss
  markers while terminal reception/recording continue. Continue accepts the gap
  and uses retained unconsumed history; a pending wait rechecks that range.
  Never match across gaps or treat a truncated line as intact. End stops the
  macro. Do not replay commands or clear other pause reasons. Exact bounds and
  gap mechanics remain to be specified.
- Default response waits to indefinite. Retain per-wait finite timeout support
  and the ability to interrupt/end a waiting run. This does not remove resource
  bounds or regex-execution limits, which remain separate decisions.
- Use .NET regex syntax, default case-sensitive matching, optional culture-
  independent case-insensitivity and numbered/named captures. Each search stays
  within one macro receive line and may match a substring; finite regex
  evaluation budgets are separate from response-wait deadlines (Q43).
- Support waiting for multiple literal/regex alternatives and return the
  selected alternative with match text/captures (Q44). At each evaluation,
  choose the earliest unconsumed receive line, then the earliest match position,
  then candidate declaration order. Commit prompt matches against currently
  available text without waiting for future longer matches or undoing committed
  matches (Q54). Reject empty literals and overall zero-length regex results;
  empty captures within positive-length matches remain valid. This also excludes
  a bare `^$` empty-line wait (Q55).
- Distinguish sending without an added ending from sending with one captured
  profile Enter ending appended, using the session's transmit encoding and
  ordering. The user's Write/WriteLine analogy matches this behavior (Q45).
  Submission completion does not prove remote command completion. Exact
  function spellings and control-character/key behavior remain open.
- Support a resumable macro pause on recording errors and by user request at
  any time. Keep receive/display/healthy recording and exclusive input ownership
  active while paused. Finish an already-started send before entering Paused,
  showing Pause requested while necessary; Stop remains available. Freeze
  remaining local sleep/finite-wait budgets, not clocks/real elapsed time or
  remote deadlines (Q29-Q31). Resume uses preserved incoming data; it does not
  replay sends.
- After recording failure, require successful explicit recording retry followed
  by a separate explicit macro Resume. Display the unfilled recording gap and
  use new log parts under the existing rules (Q32). Initial log preparation
  failures also pause, before transport starts, with the same recovery policy
  (Q34). Unrelated remaining pause reasons are not implicitly cleared.
- A user's intentional recording Pause affects recording only; the macro may
  continue. Recording Resume follows the existing new-part/no-backfill rules.
  This does not add a macro logging-control API or change the recording-failure
  pause policy (Q57).
- Preserve broadcast target checks while excluding executing, paused and
  dialog-waiting macro sessions from new operations' eligible recipients.
  Other eligible selected sessions still receive broadcast input; show the
  unavailable count. Macro completion restores eligibility for later operations
  without changing frozen recipient sets (Q58).
- On normal completion, stop or ordinary unhandled error, leave a healthy
  connection available. Ordinary errors stop the run without automatic retry;
  recording errors use the requested resumable pause instead. Disconnect still
  ends the run without automatic resumption on reconnect.
- Use the existing session recordings with formats and destination from the
  connection profile. Prefix these names with the macro filename without its
  extension.
  The date, daily sequence, and format markers follow the session-log policy.
  Q66 excludes initial name overrides/in-session renaming; detailed sanitization
  and collision handling are in the validation draft.

The `.tttym` extension and the external-editing/in-app-and-file-launch workflow
are selected. Q62 selects a dedicated interpreter and Q63 versioned source;
the consolidated drafts specify the proposed detailed language/API contract.
The language boundary is recorded in
[ADR 0004](../adr/0004-defined-macro-language-with-csharp-style-control-flow.md).

## Round 1 decisions

Question numbering is local to this macro interview and starts at Q1,
independently of other concurrent interviews. An answer accepting a recommendation
does not accept downstream implementation choices. Q9 was initially held, then
explicitly accepted; its dependent receive-matching branches are now open.

| Question | Decision | Accepted outcome or pending status |
| --- | --- | --- |
| Q1 | Trust model | Accepted: support self-authored or reviewed, trusted macros; do not promise safe execution of unknown third-party code. |
| Q2 | Local automation scope | Accepted with additions: terminal automation, control flow, string/list/number operations, date/time and elapsed-time information, and explicit invocation arguments. Add C#-style control syntax, window minimize/restore, and a timed wait whose duration is in milliseconds. Beyond required profile/vault access and application-owned logging, defer arbitrary local file operations, process execution, and separate network access. Language/runtime and the exact window-operation contract are unresolved. |
| Q3 | Attended versus unattended execution | Accepted: visible TabTty windows and ordinary vault, host-key, and credential interactions. No silent trust approval or master passwords in source/command-line arguments. Headless unattended operation is outside this scope. |
| Q4 | Relationship between a run and terminal sessions | Accepted: one run creates and controls one new terminal session/tab; loops act within that session. Existing-session attachment and multi-session orchestration are outside this scope. |
| Q5-Q6 | Vault selection | Replaced by the user's answer: the application's configured vault is the only selection. Reject the proposed per-run vault override and simultaneous distinct vaults. Preserve one shared unlock state and existing exact vault/entry/kind reference resolution. |
| Q7 | Terminal-level secret submission | Accepted: credential references support terminal login and subsequent prompts, such as Telnet login or sudo, through a dedicated secret-send operation without ordinary password strings or generated local echo. Private-key material is not exposed to string operations. This reduces exposure but is not a sandbox or remote-echo redaction guarantee. |
| Q8 | Meaning and policy of macro-based logs | Existing session recordings use profile-selected formats and destination. The prefix uses the captured macro basename. The date, daily sequence, and format markers follow the session-log policy. A macro execution trace is a separate requirement. |
| Q9 | Interaction model for waiting | Accepted after the earlier hold: target received textual command responses and prompts, including prompts without a newline, independently of the visible screen and logs. Defer full-screen application state recognition. Exact control processing, receive cursors, matching and consumption rules remain downstream decisions. |

## Round 2 decisions

Answers below were supplied on 2026-11-14. Accepted product behavior does not
authorize implementation. The user's Q19 and Q22 answers supersede the proposed
recording-error termination and 30,000 ms default/no-indefinite-wait rules.

| Question | Decision | Accepted outcome or pending status |
| --- | --- | --- |
| Q10 | Meaning of C#-style syntax | Accepted: a defined C#-style language and supported operation set with convenient inference/cast handling. Q23 subsequently prefers inferred fixed variable types; Q24 selects explicit conversions and Boolean conditions. Neither full JavaScript nor full C# execution is accepted. |
| Q11 | Authoring and launch workflow | Accepted: external editing, in-app Run macro file and selected Windows file association, new run/tab per launch, no initial integrated editor/debugger. Q25 completes the BOM-aware Unicode matrix and strict no-BOM UTF-8 policy; UTF-8-only support is superseded. |
| Q12 | Profile selection and relative paths | Accepted: one explicit connection, macro-directory-relative profile paths, existing profile-relative logging paths, no profile registration or second connection. Accepted Q26 adds a per-run base-directory override/reset. |
| Q13 | Window minimize/restore target | Accepted: target the window currently hosting the run's tab, following transfers. Minimize the entire window and restore its previous normal/maximized state; no-op when not minimized. Focus/activation details remain open. |
| Q14 | User input during execution | Accepted: block manual keys/text/paste and incoming broadcast input to the executing macro's session, while allowing browsing/copying, application controls and protocol-required replies. Preserve target selections. Q29 retains this ownership while paused. |
| Q15 | Session after macro termination | Accepted: on success, user stop or ordinary macro error, leave a healthy connection/tab available without automatic exit/Ctrl+C/disconnect. Explicit disconnect or actual connection loss terminates the run. Recording errors now pause under amended Q19. |
| Q16 | Stop guarantee | Accepted: visible stop works during timed/response waits and computation-only infinite loops without freezing the app. Cancel pending work and unsent macro input. Already transmitted bytes/remote operations cannot be undone. Q62 later selects the interpreter; draft validation defines response targets. Pause is distinct. |
| Q17 | Date/time information | Accepted: local and UTC wall-clock values, explicit formatting, and elapsed time independent of wall-clock changes. Exact syntax and timezone/offset details remain open. |
| Q18 | Ordinary macro failures | Accepted: unhandled errors stop with source location and a non-secret reason, without automatic sends/replay/retry. A failed send may have transmitted a prefix. Recording errors are the explicit pause exception under Q19. |
| Q19 | Recording failure and user pause | Amended: show recording errors and pause resumably; user-requested pause is also available. Q29-Q32 now select pause scope, send completion boundary, local timer freezing and explicit recovery; Q34 includes initial log preparation failure. Numeric bounds and races remain open. |
| Q20 | Received-text representation | Resolved through Q27-Q28: filtered individual receive lines, completed-line and unfinished-prompt waits, substring matches allowed, TAB retained, other controls/terminal sequences removed and CR/LF delimiters excluded. Do not reconstruct edited screen contents. The previous CR/LF/backspace-preserving proposal is superseded. |
| Q21 | Receive history and match consumption | Accepted: bounded history from connection startup and between waits; consume through match end, preserve following text, and allow an explicit pre-send receive boundary. Exact representation/API/overflow behavior remain open. |
| Q22 | Response-wait deadlines | Amended: indefinite by default, with per-wait finite timeout overrides retained. Waiting must remain interruptible/stoppable. A timeout error does not establish remote failure/stoppage and must not cause automatic command replay. Infinite response waits do not imply infinite regex evaluation or unlimited history. |

## Round 3 decisions

Answers were supplied on 2026-11-14. Q23 replaces the proposed dynamic variable
model with a preference for inferred fixed types, Q28 retains TAB instead of
replacing it, and Q33 rejects automatic termination in favor of a user decision.

| Question | Decision | Accepted outcome or pending status |
| --- | --- | --- |
| Q23 | Variable typing | Prefer inference from initialization expressions with a fixed variable type: infer integer for `var x = 1`, reject `x = "done"`. Q36 subsequently restricts numeric types to long/double, so this integer is long. Dynamic reassignment remains an unselected fallback only for demonstrated difficulties. Q35 selects pre-execution detection of statically knowable errors. |
| Q24 | Implicit conversion and conditions | Accepted: explicit string-to-number conversion and Boolean conditions, without JavaScript truthiness/loose equality. Use explicit conversion or string composition/interpolation. Numeric-representation details remain open. |
| Q25 | Source encoding matrix | Accepted: UTF-8 with/without BOM, BOM-marked UTF-16LE/BE and UTF-32LE/BE, no-BOM strict UTF-8, invalid-sequence errors rather than repair/legacy guessing. No promise to detect all unintended but valid byte sequences. |
| Q26 | Base-directory override/reset | Accepted: per-run base initially the macro directory; relative overrides use the current base; reset returns to the original macro directory. Other runs, process working directory and profile-relative logs are unchanged. Q38 selects four separately exposed source file identity values. |
| Q27 | Completed-line versus prompt waits | Accepted with clarification: a match spans at most one filtered receive line but may match only part of it. Separate completed-line and unfinished-prompt waits; no cross-line matching or implicit whole-line equality. |
| Q28 | Plain-line normalization | Accepted with TAB amendment: CRLF is one delimiter; LF/lone CR are delimiters; preserve TAB as the actual tab character; remove whole terminal control sequences and other controls, including backspace. Delimiters are not in match text. `abc<BS>X` becomes `abcX`, not screen-edited `abX`. |
| Q29 | Scope of macro pause | Accepted: keep connection, receiving, display, healthy recording and input exclusivity active; Stop before manual input. Macro pause does not pause recording or the remote program. Q39-Q41 now select ordinary text/decision dialogs and their run-local waiting scope. |
| Q30 | Pause requested during a send | Accepted: finish the already-started single send before Paused, with Pause requested status and Stop available. Do not start the next macro operation or replay sends. Send errors follow Q18; prepared secret plaintext must not inherit an indefinite pause lifetime. Operation-size/latency bounds remain open. |
| Q31 | Time while paused | Accepted: freeze local sleep/finite response-wait remaining time; clocks, real elapsed time, remote deadlines and liveness continue. Use preserved receive data on resume. |
| Q32 | Resume after recording failure | Accepted: explicit successful recording retry, then separate explicit macro Resume. New parts follow existing rules, missing recording is shown and not backfilled, and commands are not replayed. |
| Q33 | Receive-history exhaustion | Amended: notify the user and let them choose Continue or End. Automatic run termination is rejected. Q42 now accepts bounded recent-tail retention with explicit gaps, continuation through retained unconsumed history, and no replay. A healthy terminal connection must not be confused with macro-history loss. |
| Q34 | Initial recording preparation failure | Accepted: pause before transport on initial log creation failure, preserving saved-profile/pre-transport recording requirements. Recover under Q32 before connection. File cleanup/profile reload details remain open. |

## Round 4 decisions

The user's final complete answer on 2026-11-14 accepts Q35-Q46, amending numeric
types to long/double only and making text-input presence selectable in Q39.
Do not infer a numeric-conversion policy from an earlier interrupted reply.

| Question | Decision | Accepted outcome or pending details |
| --- | --- | --- |
| Q35 | Pre-execution checking | Accepted: reject statically knowable whole-source syntax/type/unsupported-operation errors before connection, sends, user dialogs or macro window operations. Dynamic value failures remain runtime errors. Compiler/runtime remains unselected. |
| Q36 | Numeric types | Amended: only signed 64-bit long and double, with no int type. Integer literals infer long. Numeric conversions, mixed arithmetic, division and non-finite handling are not selected by this type-set answer; see Q47-Q48. |
| Q37 | Lists | Accepted: one fixed element type, inferred where possible, with explicit element type for otherwise untyped empty initialization. Heterogeneous lists and a general object/dynamic escape hatch are outside scope. Syntax/common numeric type rules remain open. |
| Q38 | Macro file information | Accepted: full path, filename including extension, basename without final extension, and dot-prefixed extension, captured from loaded source at run start. Base-directory changes or external renames do not change these values. |
| Q39 | Dialog operations and results | Accepted with amendment: author-selectable single-line text-input presence with OK, OK/Cancel, Yes/No or Yes/No/Cancel. Distinguish accepted empty input, cancellation and each result. Closing/Esc is cancellation, never affirmation. Default buttons/result details follow Q52. |
| Q40 | Input secrecy scope | Accepted: ordinary string input only; managed secrets stay behind credential-reference operations. No implicit password handling/masking/protection guarantee for arbitrary prompt strings. A secret-input feature would require a separate contract. |
| Q41 | Dialog ownership and waiting | Accepted: identify run/current host, wait only for that macro, keep other tabs/windows and Stop available, and close a stopped run's request without returning an ordinary answer. Restore minimized hosts without guaranteeing foreground focus. Other pause reasons remain. Movement/concurrent window requests follow Q53. |
| Q42 | Overflow choice and continuation | Accepted: pause request and one notification per unresolved incident; receive/recording continue; retain a bounded recent tail with explicit loss. Continue accepts the gap and rechecks retained unconsumed history for a pending wait, without joining gaps/treating truncated lines as intact. No send replay or implicit release of other pauses. End stops. Exact bounds/gap mechanics remain open. |
| Q43 | Regex behavior | Accepted: .NET syntax, case-sensitive default, optional culture-independent case-insensitivity, numbered/named captures, substring matches within one receive line, and finite evaluation budgets separate from indefinite response waits. Exact features/flags and budget values remain open. |
| Q44 | Waiting for alternatives | Accepted: wait for multiple literal/regex alternatives and return selected alternative plus match text/captures under the common history/pause/timeout rules. Priority and zero-length handling follow Q54-Q55. |
| Q45 | Sending text and a line | Accepted: no appended ending versus one profile-configured Enter ending, using captured session encoding/ordering. The user's Write/WriteLine analogy is correct; exact API names remain contract work. Submission is not proof of remote command completion. |
| Q46 | Alternate-screen boundary | Accepted: alternate-screen entry stops the macro, including early connection output and paused/dialog states. Cancel unsent macro input and pending dialogs; keep healthy connection/display/recording and remote program running; no automatic quit/Ctrl+C or resume when normal screen returns. This is a protocol boundary, not universal full-screen-app detection. |

## Round 5 decisions

On 2026-11-14, the user accepted Q47-Q58, then accepted Q59 after clarification.
They additionally requested easier password use, then clarified that the source
is the connection profile's configured password regardless of success/failure,
not the actual credential sent or a corrected manual input. These
decisions do not authorize implementation; Q62 subsequently selects the runtime.
The separate AI
interview has since accepted input-owner exclusion, including paused macros;
the cross-feature constraints below reflect that later evidence.

| Question | Decision | Accepted outcome or pending recommendation |
| --- | --- | --- |
| Q47 | Numeric conversions | Permit implicit long-to-double conversion for assignment/mixed numeric expressions, explicitly accepting possible rounding of large integers. Require explicit double-to-long conversion, truncating toward zero and rejecting range overflow/NaN/infinity. Fixed long variables cannot directly receive double values. |
| Q48 | Arithmetic error behavior | Make long/long division return long with truncation toward zero. Report integer overflow, division by zero and non-finite double results as errors. Do not wrap integers or silently propagate NaN/infinity. Mixed-type promotion follows Q47. |
| Q49 | String literal forms | Support ordinary escaped, verbatim, interpolated and interpolated-verbatim C#-style strings. Use verbatim strings for Windows paths and interpolation for variable composition. Defer raw triple-quoted strings and implicit numeric/string mixing. Detailed escapes/format rules remain contract work. |
| Q50 | Named helpers | Support named helper functions within the same macro file, with explicit parameter/return types and ordinary local var inference. Initially defer user classes, lambdas, recursion, external source imports and user-created threads/tasks. Functions sequence through the same run/session. |
| Q51 | Recoverable errors | Add try/catch for recoverable operation/value errors such as finite wait timeout or input conversion failure. Initially defer finally. User Stop, disconnect and alternate-screen termination cannot be caught to continue the run; recording/history pauses remain coordinator-managed recovery. No implicit retry/replay is added. |
| Q52 | Dialog defaults and result shape | Return the selected button and whether a valid text value exists. Only enabled-input, non-cancel answers have text; accepted empty text remains distinct from no value. Prefer Cancel as default where offered, otherwise No for Yes/No, otherwise OK. The author chooses input presence independently of button set. |
| Q53 | Dialog movement and competing window requests | Follow a moved tab with its outstanding macro dialog, preserving text/decision state. Closing/stopping the run cancels it. Defer macro-requested minimization while that window has a pending user-action dialog; keep user-initiated window actions and Stop available. Reevaluate the current host before performing a deferred request. |
| Q54 | Alternative match order | At each evaluation, choose the earliest unconsumed receive line, then earliest match position in that line, then candidate declaration order. An unfinished prompt match commits against currently available text; do not wait for a potentially longer future match or undo a committed match when text grows. Exact incremental evaluation/resource mechanics remain open. |
| Q55 | Empty/zero-length waits | Reject an empty literal wait and a regex result whose overall match length is zero, preventing waits that succeed without consuming text. Empty capture groups inside a positive-length match remain valid. This excludes a bare `^$` empty-line wait unless an explicit later alternative is selected. |
| Q56 | Invocation arguments | Expose only non-secret invocation arguments as an ordered string list; conversion to other types is explicit in the macro. Allow arguments through in-app launch and an attended command-line launch; ordinary file double-click supplies an empty list. Exact CLI/activation framing, quoting and bounds remain to be designed. |
| Q57 | Intentional recording pause | A user's explicit logging Pause pauses only recording; the macro may continue and recording Resume uses existing no-backfill parts. Distinguish this deliberate choice from unexpected recording failure, which still pauses the macro under Q19/Q32. Do not add a script logging-control API through this decision. |
| Q58 | Broadcast eligibility during macro ownership | Preserve broadcast checks but mark executing/paused/dialog-waiting macro sessions unavailable for new broadcast operations. Exclude them from the captured recipients while allowing other eligible selected sessions; display the unavailable count. Ending the macro restores eligibility for later operations, never changes an already frozen recipient set. |
| Q59 | Authoring credential references | Accepted after clarification: add a vault-management action to copy a complete non-secret macro credential reference for pasting into an external editor. Keep existing exact vaultId/entryId/kind resolution, never lookup by display name or copy secret values. Follow-up clarification requests convenient use of the profile's configured saved-password reference regardless of actual authentication use or success; it does not request retention of a transmitted/manual password. |

Q59 clarification (subsequently accepted): the UI action helps an author select an existing
vault entry for a terminal-level secret-send operation, for example a sudo
password prompt after connection. The author would select the saved entry in
vault management, copy its macro reference, and paste that reference into the
macro. The copied content identifies the vault, entry and credential kind; it
does not contain the password or master password. TabTty resolves that reference
against the application's selected vault at use time, under the existing unlock
and identity rules. Ordinary SSH connection authentication already uses the
profile's credential reference and does not require a duplicate macro reference.
This proposal is an authoring convenience, not a change to vault selection or a
new secret-returning API. Exact pasted syntax remains open. The follow-up
profile-password request is a separate convenience feature, not a rejection
of reference-based selection for other credentials. The user's final wording
explicitly includes the configured item even when authentication fails. This
does not request retention of the actually accepted password; existing
authentication-only secret lifetimes remain binding.

## Round 6 decisions

The user accepted every Q60-Q69 recommendation on 2026-11-14 and requested the
specification draft. The default password source is the saved-password reference
configured in the connection profile, regardless of authentication outcome.
No actual authentication-password retention is selected. The language/API,
resource and acceptance details are drafted under Q69 in macro-specification.md,
macro-language.md and macro-validation.md; Q70-Q77 were subsequently accepted.

| Question | Decision | Accepted recommendation |
| --- | --- | --- |
| Q60 | Convenient profile-password submission | Let password-send operations omit the credential argument to use the configured profile password, analogous to `WritePassword()` and `WritePasswordLine()`. The line variant appends the captured profile Enter ending. Names are illustrative pending the API contract. Explicit-reference arguments select other credentials. No ordinary password string is returned; generated local echo and diagnostics exclude it. A missing profile password reference is a recoverable error, never an empty send or a guess. The default reference remains meaningful regardless of authentication success; actual terminal sending still requires a connected usable session. |
| Q61 | Reference capture, updates and retrieval failures | Capture the configured reference from the profile loaded for the connection attempt; later profile-file edits do not retarget that run. On each password-send operation, retrieve the then-current value of that entry from the sole app-selected vault and release transient plaintext after use. Thus an entry update affects later sends, while deletion/wrong kind/wrong vault/stale state fails visibly and recoverably without name fallback, hidden old-vault use or implicit selection changes. Normal shared unlock applies, and unlock cancellation fails that operation without claiming success. Preserve existing lifetimes; no copy of the actual authentication password is retained. |
| Q62 | Execution engine | Select a TabTty-owned interpreter for the defined language, with whole-source syntax/type/call-graph checks before effects and explicit pause/Stop checks during pure computation as well as waits. Run evaluation without blocking the UI and bound host operations separately. Do not execute unrestricted C# or select Roslyn scripting. This is a design choice for trusted macros, not a sandbox or measured performance claim; scheduling and resource limits follow separately. |
| Q63 | Source file shape and versioning | Keep `.tttym` as readable source with a required language-version declaration, without a JSON wrapper. Validate the version and whole loaded source before effects; reject missing/unsupported versions rather than guessing. Execute a single loaded snapshot so external edits affect only later runs. Preserve the accepted BOM-aware decoding. Exact header spelling and diagnostic coordinates belong to the formal language contract. |
| Q64 | Regex feature boundary | Support ordinary left-to-right .NET backtracking matching, including lookaround and backreferences, with invariant-culture behavior and finite per-evaluation budgets. Do not silently substitute NonBacktracking or add RightToLeft/ECMAScript modes. Evaluation timeout is a recoverable error, distinct from response-wait timeout; do not retry it automatically without limit. Exact options/capture shape and budgets remain contract work. |
| Q65 | Embedded newlines and control characters in sends | Let explicit string contents include CR, LF, TAB and control characters such as ESC/Ctrl+C through supported escapes, subject to the session's transmit codec and protocol handling. Do not rewrite embedded newlines to the Enter setting. Only the line-send variant appends one configured Enter ending, even if the supplied text already ends in a newline. Strictly preflight the whole operation before any payload; unsupported text is an error rather than replacement. Defer a separate general terminal-key API initially. Explicit scripted Ctrl+C is distinct from Stop, which never synthesizes it. |
| Q66 | Initial log-name override scope | Use the current Q8 naming rule. Keep profile-relative destinations and exclude script/argument overrides and in-session renaming. The validation draft specifies sanitization, length limits, and collision handling. |
| Q67 | Receive EOF without disconnect | At a receive-direction EOF, process final decoded text and search retained unconsumed history. Prompt waits may match the final unterminated fragment; completed-line waits still require an actual line delimiter. If no eligible match exists and no more receive data can arrive, return a recoverable end-of-input error immediately, even for an indefinite wait. Do not manufacture a newline or equate half-close with disconnect. Actual disconnect still permanently ends the macro. |
| Q68 | Locale-independent data operations | Make numeric parsing/formatting and default interpolation independent of the Windows/UI locale, with `.` as the decimal separator and no implicit locale-specific thousands parsing. Default date/time text to an unambiguous ISO 8601 form with local offset or UTC indication; allow explicit formats. UI language does not change macro semantics. Exact supported formats and data APIs follow in the contract. |
| Q69 | Completing routine contract details | After these product choices, draft the remaining grammar/API spellings, scopes, operation/result types, conservative resource budgets and acceptance scenarios within accepted behavior. Continue asking about unresolved user-visible tradeoffs, including pause/overflow races, rather than treating them as implementation details. Present the consolidated contract for final shared-understanding review; this delegation would authorize documentation only, not code/prototypes. |

## Round 7 acceptance and final review

The user accepted every Q70-Q77 recommendation on 2026-11-14 and invoked to-spec.
The explicit choices in the
[consolidated draft](macro-specification.md#accepted-final-product-decisions-q70-q77) cover
pause during connection, independent holds/repeated overflow, regex context,
truncated lines after loss, match/deadline/pause races, closing active runs,
uncertain send failure and unencrypted-password notices. They are accepted
requirements, reflected in the behavior and validation contracts. Routine grammar, API spelling, source
versioning, scalar/list operations, formatting and conservative budgets are
now concrete draft sections, rather than questions to reopen individually.

The user confirmed the consolidated contract and primary application-facing
macro-run testing seam on 2026-11-14. The to-spec publication uses ready-for-agent,
without changing initial-release scope or authorizing code. Specification
readiness is established; implementation and runtime validation remain unperformed.

## Shared macro constants follow-up

The user confirmed Q78–Q88 on 2026-11-20, with Q81 amended to use the macro
source encoding rules. The version 1 specification is ready for implementation
of shared macro constants in a macro-enabled release. The
[language contract](macro-language.md#shared-macro-constants),
[launch and trust contract](macro-specification.md#capturing-declared-constants)
and [acceptance cases](macro-validation.md#acceptance-matrix-for-later-authorized-implementation)
incorporate these decisions. The [trust decision record](../adr/0009-bind-shared-macro-constants-to-launch-approval.md)
explains the effect of editing a shared file.

| Decision | Accepted behavior |
| --- | --- |
| Q78 — Shared data | An external file defines named, read-only, non-secret values that macro statements and helpers can use. The file supplies data only. |
| Q79 — Explicit selection | Each consuming macro declares the file it uses. Several macros can declare the same file. |
| Q80 — Lifetime and approval | Read and hold the constants for one launch. Edits affect subsequent launches. Remembered execution decisions cover the macro source, ordered invocation arguments, and the captured constants. A change to the constants selects the decision for the resulting combination. |
| Q81 — File format and encoding | The user corrected the format to a sequence of macro-style initialized declarations with unique names. Decode each file independently using the macro source rules. Without a BOM, read strict UTF-8. With a BOM, accept UTF-8, UTF-16LE/BE or UTF-32LE/BE, matching the longest BOM first. Reject malformed input. |
| Q82 — Value types | Accept `var` or the scalar types `string`, `bool`, `long` and `double`. Initializers are scalar literals using the macro's numeric and string syntax. |
| Q83 — Declarations and names | At the top of the macro, declare each file with `#constants Alias "path"`. Use `Alias.Name` in statements and helpers. Different aliases can expose the same member name. |
| Q84 — File location | Accept absolute paths and resolve relative paths against the directory of the macro source. Apply the [remote read confirmation rules](macro-specification.md#loading-launch-and-source-identity) to each dependency before any potential remote access. |
| Q85 — Content identity | Include every declared file's exact encoded bytes in the execution decision. A change to a BOM, encoding, whitespace or line ending selects the decision for the resulting combination, even when all parsed values are equal. |
| Q86 — Language and compatibility | Extend `#tttym 1` with the optional directive. Earlier readers reject it before execution. The 2026-11-26 review superseded Q86's original decision to carry over trust for macros with zero declarations. The first macro-enabled release uses one [v1 trust format](macro-specification.md#macro-trust-record-v1) for every declaration count and requires fresh review of development-build decisions. |
| Q87 — Validation scope | Validate every entry in every declared file before execution, including entries the macro never references. Valid unused entries are welcome. A duplicate or invalid definition stops the launch and identifies the affected file and position. |
| Q88 — Reviewing and forgetting decisions | At launch, show each declared file's alias and resolved path and let the user inspect its captured contents. In Settings, distinguish earlier and later constants versions for the same macro and arguments. The user can forget one decision even after deleting the original files. |

For example, both a startup macro and a diagnostic macro can declare
`#constants Common "common.tttyc"`. Given the file below, both can call
`WaitPrompt(Literal(Common.Prompt), Common.TimeoutMs)` after connecting.

```csharp
string Prompt = "Ready>";
long TimeoutMs = 5000;
```

The macro and its constants file may use different encodings. A UTF-8 macro
can read a UTF-16LE constants file with a BOM. Saving that file as UTF-8 keeps
`Common.TimeoutMs` equal to 5000 and changes the content covered by approval.

## Macro editor follow-up

Macro authors who use VS Code can install an optional extension for `.tttym`
files. Editor Q1–Q17 are accepted. The specification for the extension's
first release is ready for implementation.

| Decision | Accepted behavior |
| --- | --- |
| Editor Q1 — Distribution | Offer the `.vsix` as a separate download alongside the TabTty ZIP. Identify the compatible TabTty version and explain how to install an updated VSIX manually. |
| Editor Q2 — Completion | Suggest built-in function names and show their parameter signatures. Also suggest variables in scope, helper functions from the same macro, and members of explicitly declared shared macro constants files. |
| Editor Q3 — Execution | Editing and completion work with TabTty closed. Authors save the macro and run it from TabTty or by double-clicking the file when TabTty is its Windows default app. The extension has no Run command. |
| Editor Q4 — Live diagnostics | Report syntax errors, unknown names and argument type errors at the relevant source location as the author edits. At an unfinished call such as `WaitPrompt(`, keep signature help available. For `WaitPrompt("Ready>")`, explain that the argument must be a `WaitPattern`. |
| Editor Q5 — Shared constants while editing | For a declared constants file open in the same VS Code window, use its current text, including unsaved edits. Otherwise read the saved file if it is local and the workspace is trusted (Q17). For a path that may require network access, use the document text after the author explicitly opens it. These editing rules apply to completion and diagnostics. TabTty reads the saved files at launch. |
| Editor Q6 — Standalone editing | The VSIX provides editing support on a PC without TabTty installed. It includes the parser built from the same source as TabTty and the corresponding function and type definitions. See [the shared parser decision](../adr/0010-share-macro-parser-with-vs-code.md). |
| Editor Q7 — Editing a shared constants file | Recognize `.tttyc` automatically. Authors can select the TabTty shared constants language mode for other filenames. Even with no macro open, highlight declarations and report type errors at their source, such as assigning `"5000"` to a `long`. |
| Editor Q8 — Unavailable shared constants | Report the reason once on the affected `#constants` directive. Mark a missing local file as an error at its path. For a file that may require network access, prompt the author there to open it explicitly. While the file is unavailable, suppress unknown-member errors for that alias at its use sites. |
| Editor Q9 — Go to Definition | From a variable or a same-file helper function, navigate to its declaration in the macro. From a shared constant such as `Common.TimeoutMs`, navigate to that member’s declaration in the constants file. Resolve the target against the same text used for completion, including unsaved edits in the same VS Code window (Q5). |
| Editor Q10 — Version directive completion | In a `.tttym` file missing its version directive, offer `#tttym 1` on manual completion or typing `#` at a valid position before the body, even when the body already exists. Insert the directive and a line break. See [version directive completion](#version-directive-completion). |
| Editor Q11 — Unsupported language version | If the macro declares a version the extension does not support, show one diagnostic on the directive identifying the supported version. Keep text editing and basic syntax highlighting available. Suspend type checking and function completion for that file. |
| Editor Q12 — Fixing a string passed to WaitPrompt | For a call such as `WaitPrompt("Ready>")`, offer two quick fixes on the string argument. The author chooses whether to wrap it in `Literal(...)` to match the text literally or `Regex(...)` to interpret it as a regular expression. Apply the selected edit only. |
| Editor Q13 — Hover information | For a built-in function, show its parameters, return type and a short usage note. For example, explain that `WaitPrompt` can match a line before its ending arrives and that its timeout is in milliseconds. For a variable or shared constant, show its name and type. For a same-file helper function, show its declared parameters and return type. |
| Editor Q14 — Display language | Use the VS Code display language for diagnostics, action labels, quick fixes and function descriptions. Use Japanese for a Japanese UI and English for English or other UI languages. Keep macro identifiers and type names in their source spelling. |
| Editor Q15 — Supported editing environments | Support desktop VS Code on Windows 11 x64 in a local window. Verify opening a macro on its own, opening its folder, and explicitly opening a declared constants file on a Windows network share. Defer WSL, Remote SSH and browser-based VS Code support beyond the first release. |
| Editor Q16 — Offline installation and first use | On a supported PC with desktop VS Code already installed, the author can transfer the VSIX to the PC and install it offline. Bundle all additional components needed for local editing in the VSIX. Verify that completion, diagnostics and Go to Definition work on first use without installing a separate runtime or downloading anything. |
| Editor Q17 — Workspace Trust and local constants | Use a declared local constants file for completion, diagnostics and Go to Definition if the author has it open in the same window or the macro's workspace is trusted. Only when the file is unopened and the workspace is untrusted, show one message on the `#constants` directive asking the author to open the file. Opening it enables these features immediately, including in Restricted Mode. Network paths follow Q5 in both modes. |

For an unknown member, Editor Q4 underlines the full member name. The
[member and index diagnostic examples](macro-language.md#source-positions-for-member-and-index-access)
give the matching positions for editing, launch checks and runtime failures.

### Basic syntax highlighting for strings

The VS Code TextMate grammar follows the [macro string forms](macro-language.md#strings).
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
unsupported macro version under Editor Q11.

Check the token scopes over source ranges with the grammar shipped in the VSIX.
Use the same source examples to check the shared parser's diagnostics.

| Source in the editor | Expected scopes and diagnostics |
| --- | --- |
| Write `var label = $"marker={Length("/*")}";` followed by `Sleep(0);` on the next line. Repeat with `"//"` inside the call. | The quoted argument is a string inside the expression. The following statement has its usual code scopes. Both macros pass source checking. |
| Split `var text = $"value={1 + 2} units";` immediately before `2`. | The second line starts with a number in the expression. The space and `units` are string text. The macro passes source checking. |
| Leave a quote open at the end of a line of ordinary or ordinary interpolated text. Then try a verbatim string spanning two lines, including both spellings of the interpolated verbatim prefix. | In the ordinary forms the next line starts as code and the parser reports the invalid newline. In the verbatim forms the next line starts as string text. |
| In a `.tttyc` file write `string Label = $"{{value}} {Length("/*")}";` followed by `long Next = 2;`. | The doubled braces are literal text and the inner quoted argument has string scope. The next declaration has ordinary declaration scopes. The constants parser reports interpolation in `Label`. |

### Signature help and quick fixes for call arguments

Use the shared parser's call and argument structure at the cursor for Editor
Q4. Inside a nested call, show its signature. After its closing parenthesis,
return to the enclosing call when the cursor is still within its arguments.
A comma separating list elements keeps the same argument active in that
enclosing call. A comma separating call arguments advances signature help as
soon as it is typed, even while the next argument is empty.

Inside a [string interpolation](macro-language.md#strings), use the innermost
call whose opening parenthesis and argument separators can be identified at
the cursor. Show its signature while the embedded expression and outer string
are still open. In the text portion, literal commas and escaped braces
(`{{` and `}}`) leave the enclosing call's argument active. Launch still
requires the complete expression and string.

Offer the two Editor Q12 fixes when the first argument to `WaitPrompt`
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

### Version directive completion

Use the same directive spelling for launch validation, the editor's version
diagnostic and completion. After leading whitespace and complete comments,
read `#tttym`, one ASCII space, and a nonempty decimal version number on
the same line. Use ASCII digits with no leading zero except for `0` itself.
The number ends immediately at CR, LF, CRLF or end of file. Only version
`1` is supported for execution. A well-formed leading declaration of any
other version, including `0`, triggers Editor Q11. Report the supported
version once, keep basic highlighting, and suspend type checking and function
completion. A malformed declaration has a syntax diagnostic and does not
activate the unsupported-version editing restrictions.

Use the current document for Editor Q10. A valid insertion position is outside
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
| Invoke completion on a blank line before an existing `#tttym 1`. Repeat with `#tttym 2`. | Neither document offers a second version directive. The unsupported version keeps its Q11 diagnostic. |
| Compare `#tttym 2` and `#tttym 0` with `# tttym 2`, `#tttym 01`, `#tttym 1D`, `#tttym 1.0` and `#tttym 2 // memo`. Also split `#tttym` and `2` across two lines. | Only the first two declarations trigger Q11. The others have a directive syntax error. Launch rejects all of these files. |
| Invoke completion at the start of a malformed `# tttym 2` line, then on a blank line immediately before it. | The malformed line has no insertion suggestion. On the separate blank line, accepting the suggestion inserts `#tttym 1` and leaves the malformed line available to edit. |

### Shared constants files during editing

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

Group aliases by the [normalized absolute path used at launch](macro-specification.md#capturing-declared-constants).
Preserve case distinctions in case-sensitive directories. Within one analysis,
obtain and parse each distinct file's text once under Editor Q5 and Q17. Count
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

### Hover and Go to Definition at an identifier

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

### Navigating qualified shared constants

In a reference such as `Common.TimeoutMs`, Go to Definition on `Common`
selects the alias name in the macro's `#constants Common` declaration. On
`TimeoutMs`, it goes to the member's declaration in the selected constants
file. Hover on the member shows that constant's name and type. Resolve these
tokens with the shared parser so that whitespace, comments and line breaks
around the dot preserve the reference.

After a declared alias and its dot, offer only members from that alias's file.
If the file is unavailable, the member list is empty and the reason appears
on the directive under Editor Q8. A qualified member with no resolved
definition has no hover or definition target. A local variable of the same
name remains available at its own unqualified uses.

| Editor scenario | Expected result |
| --- | --- |
| Declare `Common` from `shared.tttyc`, which defines `long TimeoutMs`. Also declare a local `string TimeoutMs`. Use `Sleep(Common /* ms */ . TimeoutMs);` and repeat with a line break before the dot. | Go to Definition on `Common` reaches its alias declaration in the macro. On the member, it reaches `TimeoutMs` in the constants file and hover shows `long TimeoutMs`. On an unqualified use of the local, hover shows `string TimeoutMs`. |
| Make the constants file unavailable and request completion after `Common.`, then hover or request Go to Definition on `TimeoutMs` in `Common.TimeoutMs`. | The completion list is empty and neither member operation resolves to the local variable. The alias still leads to the macro's directive, which explains why the file is unavailable. |

### Variable scope while editing incomplete macros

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

## Historical branch inventory

The inventory below records earlier planning, not current blockers or unanswered
questions. The consolidated behavior/language/validation drafts supersede it.

- Trust and local capabilities (Q1-Q2)
  - Language/runtime comparison under the Microsoft/OpenSSL dependency policy;
    exact syntax, types, numeric limits, lists, scopes and function/error APIs.
    Q47-Q51 settle the broad numeric, string, helper and recoverable-error rules.
  - Versioned `.tttym` contents, source encoding, external editing versus an
    in-app editor, and syntax diagnostics. The external-editing workflow is
    accepted, and Q25 selects the BOM-aware Unicode matrix.
  - Execution isolation, CPU/memory limits, regex bounds, and stopping a loop
    that never reaches a terminal operation.
  - Exact date/time, timezone, elapsed-time, formatting, argument and information
    APIs; locale-independent execution and localized UI errors.
  - Loaded macro file identity and metadata, fixed inferred types, numeric/list
    rules, pre-execution checks and the scope of dynamic input validation.
- Invocation and session ownership (Q3-Q4 and the added window operations)
  - Launch entry points, arguments, relative-path bases, file activation, UI
    routing, concurrent-run limits and identifying a run separately from its
    source file.
  - Ordinary user input, paste, broadcast input and tab movement during a run.
  - The host window affected by minimize/restore, previous maximized state,
    focus/activation, authentication dialogs, other tabs, and competing window
    operations from multiple runs.
  - Send completion versus remote command completion, Enter/control characters,
    encoding, pacing, partial writes and cancellation.
  - Success, error, user stop, disconnect and application exit; treatment of the
    session and unsent input, with no implicit replay on reconnect.
  - Resumable pause versus irreversible stop; pause requests during send,
    connect/authentication, wait, computation and window operations; multiple
    simultaneous pause reasons; manual-input ownership and disconnect while paused.
  - Macro text/decision dialogs: results/cancellation versus Stop, current host,
    restoration, tab movement/closing, simultaneous requests and ordinary versus
    secret input. Do not inherit application-wide modal blocking automatically.
- Single selected vault and secret use (Q5-Q7)
  - Convenient submission from the profile's configured saved-password reference
    (source settled by the user's final clarification), reference capture and
    current-value retrieval, update/deletion/failure behavior. Do not retain
    actual authentication passwords or use corrected input as the default.
  - Exact credential-reference expression/resolution, unlock cancellation and
    shared concurrent first-use prompts under the existing single-vault model.
  - Changes to the application-selected vault during a run; preserve identity
    checks without inventing an independent per-macro vault selection.
  - The same vault/unlock state serves ordinary sessions and macros. The macro
    feature does not introduce vault-management/write operations.
  - Credential selection for terminal-level login, local-echo suppression,
    secret lifetime, plaintext transports and remote echo in recordings.
- Logging (Q8)
  - Naming sanitization, collisions, source edits/renames, optional overrides,
    naming precedence, paths and part lifecycle.
  - Effect of recording failures on macro execution and any separate diagnostic
    trace, with explicit treatment of secrets and command arguments.
  - Detailed recording-error pause/recovery and initial log preparation failure
    versus failure after connection. Q57 settles intentional recording Pause as
    independent of macro execution.
- Waiting and command flow (Q9/Q21/Q27 accepted, Q28 retains TAB;
  Q22 defaults to indefinite, Q33 requires a Continue/End choice)
  - Literal/regex options and captures, matching multiple alternatives, receive
    encoding, SSH output streams, controls, CR/backspace and multiline matches.
  - Subscription before initial output, bounded history, matching cursors,
    consumption of matches, and prompt/response races around sending.
  - Wait timeouts versus regex evaluation timeouts, cancellation, buffer
    overflow, disconnect, and explicit recovery without automatic command replay.
  - Local timer freezing, incoming data during pause, EOF without a match and
    required-history exhaustion during an indefinite wait or pause.
  - Gap-aware bounded recovery after the user's choice, truncated lines,
    pending match results, incremental evaluation under accepted Q54 ordering,
    positive-length enforcement under Q55 and capture ownership.
  - Accepted alternate-screen entry termination (Q46), including short-lived
    entry/exit in one receive batch, early output and paused/dialog states.
- Cross-feature integration
  - Broadcast checks remain separate from eligibility; Q58 accepts behavior
    for macro-owned targets without changing frozen recipient sets.
  - The completed AI contract excludes control during executing/paused macros
    and permits read-only sharing subject to independent broadcast exclusions.
    Active broadcast checked targets cannot start sharing, even if macro-owned.
    Permitted sharing turns its check OFF/disabled, and ending sharing leaves
    it OFF. This accepted AI-specific rule is distinct from macro Q58 retaining
    checks for sessions without AI sharing.
  - A healthy connection survives Macro Stop, so its existing independent SFTP
    work is not stopped merely because the macro ends. A policy change would
    need a separate decision; no macro SFTP API is selected here.
- Final contract
  - Acceptance scenarios, amendments to baseline contracts, glossary terms,
    ADRs for substantial trade-offs, and implementation-readiness review.

## Existing constraints and observed implementation

Read-only repository inspection on 2026-11-12 found initial-release code and a
2026-11-11 implementation report. Older draft statements that implementation
has not begun are historical, not a reason to assume the code is absent.
No macro runtime or matching API was found. No code was changed or tested for
this interview.

- A saved profile and a profile registration are different concepts. Core
  connection reads a file independently of registration, while the current
  ordinary UI opening path registers it. The requested macro path must preserve
  that distinction.
- Logging starts according to the saved profile and prepares its files before
  transport startup. Macro-based names are anticipated by the future-macro
  constraints. A recording-disabled session cannot enable recording midway.
- Current vault selection is application-wide. Credential references require
  exact `vaultId`, `entryId`, and `kind`; choosing another file does not authorize
  matching an unrelated credential by name.
- Receive observation must not consume data away from the terminal/logger or
  depend on screen scraping. Output may arrive before connection completion;
  a simple subscription after connecting can miss a prompt.
- Text recording finalizes edited normal-screen lines and is not a source for
  immediate prompt matching. Macro match consumption refers to its own search
  position, never removal from the terminal/logger. A boundary captured before
  sending limits the search range but cannot prove that later output is a
  response to that particular command.
- SSH DATA and separately sent stderr retain their independent decoder/parser
  state. The existing completed-operation composition must not be replaced by
  re-decoding their concatenated Raw bytes for macro text. Macro history limits
  and EOF-without-match outcomes still require their own contract.
- Existing future-macro constraints terminate a run on disconnect and prohibit
  automatic resumption or replay after reconnect. Any multi-connection proposal
  must explicitly revisit the meaning of an intentional disconnect.
- Secret values must stay out of diagnostics, generated macro source, command
  lines and application-generated local echo. Remote echo can still expose a
  secret in session recordings; Telnet does not encrypt transmission.

Round 2 window/input inspection also found the following constraints:

- [The accepted split-layout ADR](../adr/0002-two-level-splits-with-one-session-per-tab.md)
  keeps one session per terminal tab and moves that tab between groups/windows
  without changing its session. The later Q13 answer selects that tab's current
  host window as the macro operation target.
- [Existing activation behavior Q115](window-lifecycle-proposals.md) restores
  the pre-minimization normal/maximized state. The current file-activation code
  instead sets a minimized window to Normal; that implementation difference
  is not a macro requirement or authorization to change code in this interview.
- Broadcast target selection is retained under the concurrent
  [broadcast/split interview](broadcast-and-split-issue.md). Do not silently
  clear those selections to implement a proposed macro-input exclusion.
- Windows foreground activation is separately constrained by the OS; successful
  restoration must not be assumed to guarantee foreground focus. See
  [Microsoft SetForegroundWindow](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow).

Related documents: [future macro constraints](future-macro-design.md),
[profiles](connection-profiles-issue.md), [authentication](authentication-issue.md),
[vault](credential-vault-issue.md),
[session and recording](../specification/session-and-recording.md),
[persistence and windows](../specification/persistence-and-windows.md), and
[implementation status](../specification/implementation-status.md).

## Primary guidance checked on 2026-11-12

- [Microsoft AssemblyLoadContext](https://learn.microsoft.com/en-us/dotnet/api/system.runtime.loader.assemblyloadcontext?view=net-10.0)
  and [secure coding guidance](https://learn.microsoft.com/en-us/dotnet/standard/security/secure-coding-guidelines):
  assembly loading separation is not a security boundary for arbitrary code.
- [Microsoft regex guidance](https://learn.microsoft.com/en-us/dotnet/standard/base-types/best-practices-regex):
  trusted patterns, execution timeouts and bounded inputs are distinct concerns;
  a timeout or NonBacktracking is not a boundary for malicious patterns.
- [OWASP secrets in memory](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html#25-handling-secrets-in-memory)
  and [logging exclusions](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html#data-to-exclude):
  minimize secret lifetime/copies and exclude passwords and keys from ordinary
  diagnostic logs. This does not imply that arbitrary terminal output can be
  reliably redacted.

## Additional language and cancellation evidence for round 2

- [Microsoft Roslyn Syntax API](https://learn.microsoft.com/en-us/dotnet/csharp/roslyn-sdk/get-started/syntax-analysis)
  describes syntax-tree analysis; [Roslyn scripting examples](https://github.com/dotnet/roslyn/blob/main/docs/wiki/Scripting-API-Samples.md)
  describe hosting a C# execution engine. Selecting C#-style syntax does not
  itself select full C# execution. A supported subset and its behavior would
  need an explicit TabTty language specification.
- [Microsoft managed cancellation](https://learn.microsoft.com/en-us/dotnet/standard/threading/cancellation-in-managed-threads)
  is cooperative. A cancellation token alone does not stop a loop that never
  observes it. [Microsoft thread destruction guidance](https://learn.microsoft.com/en-us/dotnet/standard/threading/destroying-threads)
  states that `Thread.Abort` is unsupported on current .NET and discusses
  separate processes for third-party code needing forced termination. This
  evidence motivates a product stop requirement without selecting a runtime.

## Round 3 evidence and constraints, checked 2026-11-14

- [Microsoft implicit local typing](https://learn.microsoft.com/en-us/dotnet/csharp/programming-guide/classes-and-structs/implicitly-typed-local-variables)
  distinguishes C# `var` inference from dynamic variables.
  [Microsoft dynamic](https://learn.microsoft.com/en-us/dotnet/csharp/advanced-topics/interop/using-type-dynamic)
  and [boxing/unboxing](https://learn.microsoft.com/en-us/dotnet/csharp/programming-guide/types/boxing-and-unboxing)
  describe separate runtime-binding and representation concepts. Record the
  desired macro experience (omitted type names/casts, possible reassignment) as
  product semantics without selecting .NET `dynamic` or a storage representation.
- JavaScript [Boolean conversion](https://tc39.es/ecma262/multipage/abstract-operations.html#sec-toboolean)
  and [loose equality](https://tc39.es/ecma262/multipage/abstract-operations.html#sec-islooselyequal)
  are independent rules. A JavaScript-like typing preference is not acceptance
  of these conversions.
- [Unicode BOM guidance](https://www.unicode.org/faq/utf_bom.html) and
  [Microsoft StreamReader](https://learn.microsoft.com/en-us/dotnet/api/system.io.streamreader.-ctor?view=net-10.0)
  describe UTF-8/16LE/16BE/32LE/32BE BOMs. Recognizing those marks does not decide
  the product's accepted encoding matrix. No-BOM data has no universally
  reliable encoding identification; the Q25 default is an explicit format rule.
- Strict decoding is a separate choice from BOM detection. Microsoft documents
  invalid-sequence error handling for
  [UTF-8](https://learn.microsoft.com/en-us/dotnet/api/system.text.utf8encoding.-ctor?view=net-10.0),
  [UTF-16](https://learn.microsoft.com/en-us/dotnet/api/system.text.unicodeencoding.-ctor?view=net-10.0),
  and [UTF-32](https://learn.microsoft.com/en-us/dotnet/api/system.text.utf32encoding.-ctor?view=net-10.0).
  Do not claim that strict decoding detects every file written in an unintended
  encoding when its bytes are also valid in the selected one.
- After a later payload failure stops recording, the connection and receiver
  stay active. Explicit retry opens new parts. Raw and Text immediately admit
  newly eligible received bytes. Text emits an eligible continuation as a
  fragment. Failure of a part's first payload follows the recording-start
  policy, including on retry. Macro pause does not stop remote execution.
  See [session and recording](../specification/session-and-recording.md).
- Pause requests and send completion need a separate contract from Stop.
  Cancelling a prefix and then replaying a whole send on Resume would violate
  the accepted no-replay rule. Q30 now accepts finishing the current send before
  Paused. This is a product contract, not an implementation or a promise of
  instantaneous pause.
- The macro-history budget is separate from transport queues. Waiting forever
  or pausing does not authorize unbounded history. The user replaced automatic
  Q33 run failure with a Continue/End decision. Actual retention and continuation
  policy are now selected in Q42 and must not be misreported as a transport failure
  or disconnect a healthy session. Exact limits remain to be specified.
- Credential references may survive a pause, but prepared plaintext secret
  buffers must not inherit an indefinite pause lifetime. Preserve the existing
  [authentication policy](authentication-issue.md); final pause/send mechanics
  must specify credential retrieval and cleanup at their actual use boundaries.

## Round 4 evidence and constraints, checked 2026-11-14

- Read-only inspection found no macro parser/compiler/typechecker/runtime or
  adopted Roslyn dependency. Inferring fixed types from initialization
  expressions can be specified through a finite set of expression/API typing
  rules without adopting all C# generic/overload/lambda inference. This is a
  design inference, not a measured implementation-cost claim; no demonstrated
  difficulty currently justifies automatically choosing the Q23 dynamic fallback.
- Existing application dialogs show current-host resolution and cancellation
  examples, but their application-wide modal/file-activation behavior is not
  automatically suitable for an indefinite macro prompt. Q41 deliberately asks
  about run-local waiting; keep pending Stop/cancellation separate from an
  ordinary dialog result. See [window persistence](../specification/persistence-and-windows.md).
- Finite macro-history capacity, continued terminal reception and an indefinite
  user decision cannot preserve every incoming character simultaneously. The
  bounded recent-tail/drop strategy in Q42 is now accepted, with explicit
  loss indication and a Continue/End choice; it has not been implemented. Preserve
  existing recording and protocol queue rules independently of this choice.
- [Microsoft regex options](https://learn.microsoft.com/en-us/dotnet/standard/base-types/regular-expression-options#compare-using-the-invariant-culture)
  documents default case-sensitive behavior and culture-dependent IgnoreCase.
  Q43 selects CultureInvariant behavior even when case-insensitivity is requested
  inline. [Grouping constructs](https://learn.microsoft.com/en-us/dotnet/standard/base-types/grouping-constructs-in-regular-expressions)
  documents numbered/named captures.
  [MatchTimeout](https://learn.microsoft.com/en-us/dotnet/api/system.text.regularexpressions.regex.matchtimeout?view=net-10.0)
  is a separate, approximate per-match evaluation limit; it is not a strict
  instantaneous cutoff or the response-wait deadline. NonBacktracking excludes
  some constructs, so a dialect choice does not settle every allowed feature.
- The existing [terminal contract](../specification/terminal-and-encodings.md)
  supports alternate-screen entry through DEC private modes 47, 1047 and 1049;
  mode 1048 only saves/restores the cursor. An ordered entry event can be
  detected even if entry/exit occur within one receive batch; a final UI snapshot
  alone can miss that event. Early connection output and paused runs also need
  observation under accepted Q46. No macro observer has been implemented.
- [Vim's official tips](https://raw.githubusercontent.com/vim/vim/master/runtime/doc/tips.txt)
  documents disabling the screen switch with `:set t_ti= t_te=`.
  [xterm control sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)
  defines the alternate-screen controls. Therefore Q46's observable protocol
  boundary cannot be described as detecting every full-screen application.
  It is not process-name/title detection and does not automatically quit Vim.

## Round 5 evidence and constraints, checked 2026-11-14

- The final complete Q36 answer selects only long and double. It did not itself
  approve a conversion policy from a superseded partial reply; the later
  Q47-Q48 acceptance now establishes conversion/arithmetic behavior.
  [Microsoft numeric conversions](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/builtin-types/numeric-conversions)
  documents implicit long-to-double conversion in C# and possible precision
  loss. From the documented binary64 representation, all integers between
  -2^53 and +2^53 inclusive are exactly representable; some larger integers are
  also exact, but not every long is. This is a mathematical consequence, not
  a tested TabTty implementation claim.
- [Microsoft explicit numeric conversions](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/language-specification/conversions#1032-explicit-numeric-conversions)
  describes double-to-long truncation toward zero and checked overflow handling.
  [Arithmetic operators](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/operators/arithmetic-operators)
  distinguishes integral division/overflow from double NaN/infinity behavior.
  Accepted Q47-Q48 are explicit macro-language choices, not automatic inheritance
  of C#. In particular, non-finite double results are errors in this language.
- [Microsoft strings](https://learn.microsoft.com/en-us/dotnet/csharp/programming-guide/strings/)
  documents ordinary, verbatim and interpolated forms. Q49 selects a supported
  subset; it does not adopt every current C# string feature.
- The accepted [broadcast contract](../specification/broadcast-and-split-views.md)
  separates remembered checks from eligible recipients and freezes active
  operations. Q58 extends eligibility for macro ownership; it must not erase
  checks, queue input for later readiness or mutate frozen recipients.
- At the round 5 inspection, the [AI collaboration interview](ai-terminal-collaboration-issue.md)
  had accepted Q1-Q8 and Q16 was pending. The round 6 check below supersedes
  that snapshot. Do not broaden AI APIs to launch macros through this interview.
- Credential references already require exact vaultId/entryId/kind; names are
  duplicate-capable labels and cannot serve as lookup identity. The current
  vault management UI shows entryId but has no dedicated complete-reference
  copy operation. Accepted Q59 adds that authoring operation without exposing
  secrets. See [profile management](profile-management-proposals.md),
  [vault format](../specification/vault-format.md) and
  [persistence](../specification/persistence-and-windows.md).
- Existing application vault-path changes discard the old unlock state, and
  wrong/missing/type-mismatched references fail without fallback. Macro behavior
  during an application vault-path change remains a separate unresolved branch.
  The proposal exposes the saved password through the password accessor. The
  SSH username belongs to the connection profile.

## Round 6 evidence and constraints, checked 2026-11-14

- Password retrieval in `TerminalTab` first uses the saved
  reference, then requests fresh input after a failed attempt without silently
  updating the vault. In `SshSessionWire.AuthenticateAsync`, the Password send
  scope disposes its secret and writer before reading the next success/failure
  response. Successful authentication returns without an exported credential
  result. Thus rereading the configured entry cannot prove reuse of the actual
  accepted password. The [authentication contract](authentication-issue.md) and
  [vault format](../specification/vault-format.md) also end ordinary temporary
  credential ownership at authentication completion. The user's final
  clarification removes the need for that lifetime amendment: the desired
  source is the profile's configured saved-password reference even after a
  failed attempt, not the actually accepted value. No retention extension is
  selected or proposed in the current frontier.
- Password may be an accepted partial-success factor before another method
  completes authentication. Keyboard-interactive uses distinct, potentially
  multiple prompts and rounds; its responses are not classified as reusable
  passwords by prompt text or echo flags. See the accepted
  [SSH authentication choices](ssh-authentication-proposals.md) and
  [RFC 4256](https://www.rfc-editor.org/rfc/rfc4256.html). Key passphrases and
  vault master passwords are different secrets, never substitute profile
  passwords. Telnet/serial connection readiness has no built-in account login
  or initial profile-password binding; an explicit reference remains available
  for terminal-level login without inventing a default credential.
- [OWASP secrets-in-memory guidance](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html#25-handling-secrets-in-memory)
  calls for minimizing plaintext lifetime/copies and clearing owned buffers.
  [Microsoft SecureString guidance](https://learn.microsoft.com/en-us/dotnet/api/system.security.securestring?view=net-10.0)
  does not recommend SecureString for new .NET development;
  [ZeroMemory](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.cryptographicoperations.zeromemory?view=net-10.0)
  clears the supplied buffer, not all runtime/OS copies. Preserve the accepted
  use-boundary cleanup; the clarified convenience request requires only a
  reference, not retention of an authentication-secret value through pauses.
- Saved entries can be updated or deleted, the app-selected vault path can
  change, and external file changes can mark a vault stale. Existing exact
  reference resolution fails rather than selecting a same-named substitute.
  Q61 proposes capturing reference identity while retrieving current values,
  preserving update/deletion effects on subsequent use. Authentication success
  is not the criterion for selecting that default reference.
- The app targets .NET 10/WPF; no Roslyn scripting or macro execution engine is
  adopted. [Microsoft cooperative cancellation](https://learn.microsoft.com/en-us/dotnet/standard/threading/cancellation-in-managed-threads)
  requires execution to observe cancellation; simply passing a token cannot stop
  an uncooperative loop. [Thread destruction guidance](https://learn.microsoft.com/en-us/dotnet/standard/threading/destroying-threads)
  rules out Thread.Abort on modern .NET. These facts motivate Q62, without proving
  any proposed interpreter's performance or selecting numeric resource limits.
- [Microsoft regex options](https://learn.microsoft.com/en-us/dotnet/standard/base-types/regular-expression-options#nonbacktracking-mode)
  confirms that NonBacktracking excludes lookaround/backreferences. Existing
  highlight limits (including 50 ms evaluation and 65,536 UTF-16-unit lines)
  did not automatically establish macro limits. The resource draft now proposes
  those values explicitly along with aggregate matching limits. .NET MatchTimeout is approximate and not a
  guaranteed Stop-latency bound. Q64 must precede the detailed resource contract.
- The round 6 inspection saw AI Q1-Q27 accepted. The later consolidated
  [AI contract](../specification/ai-collaboration.md) supersedes that snapshot:
  sharing includes accepted OFF/disabled check behavior and does not restore
  the old check on end. Macro Q58 retains checks only where that independent
  AI-specific rule does not apply. AI cannot take input from a paused macro.
- [SSH EOF/close rules](../specification/transports-and-authentication.md)
  distinguish receive-direction EOF from connection closure. Final decoder/parser
  processing and log-tail flushing do not themselves establish a macro line
  delimiter. Q67 proposes the macro-specific no-more-input outcome while
  preserving disconnect termination and the prompt/completed-line distinction.
