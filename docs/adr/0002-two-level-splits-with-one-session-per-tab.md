---
status: accepted
---

# Keep one terminal session per tab at both levels of splitting

A window splits into tab groups with independent tab bars. A terminal tab
splits into panes that view the same session. This lets people arrange
connections and browse different parts of one connection's output while
keeping a single target for movement, recording and broadcast input.

Size the shared terminal grid from the full tab content area and the tab's
font and zoom. Splitting or focusing a pane leaves the remote grid unchanged.
Each pane shows the portion that fits and owns its scroll position, selection
and search navigation. [Split views and broadcast](../specification/broadcast-and-split-views.md)
specifies resizing and targeting.
