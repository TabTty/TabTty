---
status: accepted
---

# Define a macro language with C#-style control flow

TabTty interprets a defined set of operations with
C#-style control flow. Variables keep the type inferred from their initializer.
Checking the complete source before effects and providing checkpoints in
computation and waits give Pause and Stop predictable behavior.

TabTty owns the [grammar](../drafts/macro-language.md), diagnostics, resource
limits and [execution rules](../drafts/macro-specification.md). Macros run
with the user's authority. The language offers no general CLR access or
security sandbox.
