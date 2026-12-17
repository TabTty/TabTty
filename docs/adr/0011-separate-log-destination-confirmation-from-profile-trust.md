---
status: accepted
---

# Separate log destination confirmation from profile trust

Application defaults and macro arguments can change the log destination
without changing the profile. Bind [profile trust](../specification/profile-trust.md)
to the normalized location and exact file contents. Resolve the destination
independently and ask for approval when a confirmed drive mapping changes.

This keeps redirected output subject to review even on an already trusted
connection. Declining the new mapping fails [recording preparation](../specification/session-and-recording.md#initial-recording-preparation).
A required recording that cannot start prevents connection or ends the
established session, including on resume or retry.
