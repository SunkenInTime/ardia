# X11 frames

An `Expose` only asks the frame timer for a frame, it never draws from the loop that reads X events. A page that moves uncovers part of its window, so a frame drawn there moved the page again and the loop went on until the animation ended. Chromium shares the thread and got no turn, so the page kept its old size (#17233).

# X11 window placement

A window manager can move and resize a window before publishing its state. Keep the last confirmed normal frame through that sequence, and use the frame before a state-first resize when the user maximizes immediately after resizing (#15465).

Call `confirm_window_bounds()` when saving a settled frame. If an external maximize sends geometry first, X11 cannot distinguish a just-finished resize from an intermediate step of that maximize. If geometry only changes before the state, the last confirmed frame wins. If it changes on both sides, use the frame immediately before the state change.

Property notifications carry the atom but no value. If a focus notification is still queued when the window manager publishes maximization, both notifications can read the same maximized state. The restore frame then stays at the confirmed size. For a framed window whose live size has already advanced, X11 also lacks the old screen position unless the manager sends a synthetic configure.

A frame change on each side of a state notification can mean a quick resize and maximize, or a maximize and quick restore. When the state clears before either frame settles, use the latest geometry provisionally until the restore configure arrives. Three geometry-first toggles before any save can therefore mistake the last maximize for a restore. Switching between fullscreen and maximized preserves the normal frame. When fullscreen clears first, retain its earlier geometry so the second clear can recognize a restore that already arrived (#15465). If the two clears are separate actions within the save delay, the maximized frame can appear as the normal frame until the restore configure arrives (#15492). Maximization axes and GTK tile edges can describe one action across several properties, so only the first constraint starts the transition and only the last one ends it.

If no configure arrives within the 250 ms save delay, an entering window keeps its last confirmed normal frame and a restoring window accepts its live geometry. A later restore configure updates the saved frame again. An app request during a pending restore leaves the frame untouched. Only deduplicate observations while a save is pending, since clearing a tile can change the state without changing either reported rectangle.

# X11 page windows

A page shown with a hole in it has no window background. When a shape change uncovers more than 25 rectangles, the X server wipes the box around all of them, and a rounded hole that moves while the page gets wider turned most of the page black until Chromium drew again. The background comes back when the page or its window hides or the hole closes, so a page that hasn't drawn yet never shows old pixels. X11 can't say which background a window had, so the page gets pixel 0 back, the one Chromium makes its page windows with (#17282).
