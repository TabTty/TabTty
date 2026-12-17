---
status: accepted
---

# Share selected terminal sessions with a local MCP host

A local external application owns the conversation, model and orchestration.
TabTty owns the terminal and grants access to an existing session to one
identified integration counterpart. Separating output sharing from input
control lets a person take over typing while continuing to share the screen
and retained text, including output received before sharing began.

The host launches a bundled stdio bridge that connects to the running GUI.
This keeps authorization in one process, works offline and requires no
listening network endpoint. An integration may serve several conversations.
A client-supplied name cannot establish identity or isolate those conversations.

Ending sharing revokes both permissions. Restart restores neither. The
[tool contract](../specification/ai-collaboration.md) limits the available
operations. The [transport contract](../specification/ai-collaboration-transport.md)
defines process binding, protocol negotiation and framing.
