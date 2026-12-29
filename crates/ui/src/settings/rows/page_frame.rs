use super::{Control, Custom, Pane, Row, When, row};

pub(super) const AROUND_THE_PAGE: Row = row("appearance.pageFrame", Pane::Appearance, "Page frame", "Frame around the page", Control::Custom(Custom::PageFrame))
.says("0 is borderless.")
.keys("border borderless edge to edge margin inset padding rounded corners corner radius frame gap full bleed arc compact no borders frameless borderless mode")
.when(When::StandardLayout, "Turn off Minimalism mode to use this");

pub(super) const ROUNDED_CORNERS: Row = row("appearance.roundedCorners", Pane::Appearance, "Page frame", "Rounded corners", Control::Toggle("roundedCorners"))
.explains("With no frame, rounds the page beside the sidebar, the hidden sidebar when it slides out, and pages in Peek.")
.keys("rounded corners rounded sidebar round sidebar square sidebar hidden sidebar floating sidebar page corners round page square corners straight corners peek peek corners corner radius borderless frameless edge to edge")
.when(When::Frameless, "Set Frame around the page to 0");

pub(super) const IN_FULL_SCREEN: Row = row("appearance.fullScreenFrame", Pane::Appearance, "Page frame", "In full screen", Control::Custom(Custom::FullScreenFrame))
.says("Keep the frame, or remove it.")
.keys("fullscreen full screen borderless edge to edge zero none frame inset margin zero in full screen auto hide autohide sidebar tabs hidden")
.when(When::Framed, "Turn off Minimalism mode and set the page frame above 0");
