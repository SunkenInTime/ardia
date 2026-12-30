# X11 frames

An `Expose` only asks the frame timer for a frame, it never draws from the loop that reads X events. A page that moves uncovers part of its window, so a frame drawn there moved the page again and the loop went on until the animation ended. Chromium shares the thread and got no turn, so the page kept its old size (#17233).

# X11 window placement

A window manager can move and resize a window before publishing its state. Keep the last confirmed normal frame through that sequence, and use the frame before a state-first resize when the user maximizes immediately after resizing (#15465).

Call `confirm_window_bounds()` when saving a settled frame. If an external maximize sends geometry first, X11 cannot distinguish a just-finished resize from an intermediate step of that maximize. If geometry only changes before the state, the last confirmed frame wins. If it changes on both sides, use the frame immediately before the state change.

Property notifications carry the atom but no value. If a focus notification is still queued when the window manager publishes maximization, both notifications can read the same maximized state. The restore frame then stays at the confirmed size. For a framed window whose live size has already advanced, X11 also lacks the old screen position unless the manager sends a synthetic configure.

A frame change on each side of a state notification can mean a quick resize and maximize, or a maximize and quick restore. When the state clears before either frame settles, use the latest geometry provisionally until the restore configure arrives. Three geometry-first toggles before any save can therefore mistake the last maximize for a restore. Switching between fullscreen and maximized preserves the normal frame. When fullscreen clears first, retain its earlier geometry so the second clear can recognize a restore that already arrived (#15465). If the two clears are separate actions within the save delay, the maximized frame can appear as the normal frame until the restore configure arrives (#15492). Maximization axes and GTK tile edges can describe one action across several properties, so only the first constraint starts the transition and only the last one ends it.

If no configure arrives within the 250 ms save delay, an entering window keeps its last confirmed normal frame and a restoring window accepts its live geometry. A later restore configure updates the saved frame again. An app request during a pending restore leaves the frame untouched. Only deduplicate observations while a save is pending, since clearing a tile can change the state without changing either reported rectangle.

# X11 window outline

A window that was rounded never goes back to having no outline. Maximized, it gets one rectangle of its full size. GNOME turns the outline into a mask and, for a window without its frame, doesn't clear the mask when the outline goes away. If it had already drawn the window at its new size, the window stayed cut to its old one (#17625).

# X11 page windows

A page shown with a hole in it has no window background. When a shape change uncovers more than 25 rectangles, the X server wipes the box around all of them, and a rounded hole that moves while the page gets wider turned most of the page black until Chromium drew again. The background comes back when the page or its window hides or the hole closes, so a page that hasn't drawn yet never shows old pixels. X11 can't say which background a window had, so the page gets pixel 0 back, the one Chromium makes its page windows with (#17282). Where the first frame is watched (`native_views/first_frame.rs`), it gets its host's colour instead, and a page that goes up over another in a tab switch has none, so the old page stays in view until the new one draws. If it hasn't drawn when the switch reaches its limit (`SWITCH_HOLD_TIMEOUT` in `crates/ardia-ui/src/window/switch_hold.rs`), its host gets its colour back, and so does the page unless it has a hole. If the page still hasn't drawn `GRACE_BEFORE_A_WIPE` later, once the waiting events are read, it is cleared to that colour (#16668).

# A page's first frame

XDamage also reports what the X server does itself: moving a page, or a menu closing over it. So a report counts as the first frame only if it spans three quarters of one side and a quarter of the other of what showed when the watch was armed, and came before GPUI's next change to the page. Every change arms a new watch and asks the page to draw. The replaced watches keep counting for what they saw before the change, because a busy main thread reads a frame's report after it has already handled the page's next shape change; without that, a page that had drawn was cleared when the switch reached its limit (#16668). A replaced watch is forgotten at the first report from a newer one, since X sends reports in order. A page is cleared only after the waiting events are read, for the same reason. A frame that reaches the X server between that read and the clear is still wiped, and drawn again when the page answers the request that follows.

# Text from input methods

The XIM client reads from `fast::xim_text::XimConnection`, not from the X connection itself. Its decoder takes the escape sequence back to ASCII (`ESC ( B`) for text and forgets character sets chosen earlier, so `あ1` arrived as `あ(B1` and `việt` as `việ`. The library reads and decodes a message in one call, so the connection rewrites the text before the decoder sees it. Remove `fast/xim_text.rs` once `zed-xim` remembers the character sets itself (zed-industries/xim-rs#2, zed-industries/xim-rs#5). Half-width katakana is still wrong, because the decoder has no such character set (#19447).
