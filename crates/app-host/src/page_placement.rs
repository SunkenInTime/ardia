use gpui_platform::NativeViewFrame;
use serde_json::json;

pub(crate) fn place_args(
    view: u64,
    placement: &NativeViewFrame,
    seq: u64,
    shown_now: bool,
) -> String {
    let mut args = json!({
        "view": view.to_string(),
        "seq": seq.to_string(),
        "now": shown_now,
        "x": placement.frame.origin.x,
        "y": placement.frame.origin.y,
        "width": placement.frame.size.width,
        "height": placement.frame.size.height,
        "clipX": placement.visible.origin.x - placement.frame.origin.x,
        "clipY": placement.visible.origin.y - placement.frame.origin.y,
        "clipWidth": placement.visible.size.width,
        "clipHeight": placement.visible.size.height,
        "scale": placement.scale,
    });
    let radii = placement.radii;
    if radii != gpui::Corners::default() {
        args["radii"] = json!([
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left
        ]);
    }
    args.to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn a_page_is_placed_with_its_frame_and_a_clip_relative_to_that_frame() {
        let placement = NativeViewFrame {
            frame: gpui::Bounds {
                origin: gpui::point(10, 20),
                size: gpui::size(800, 600),
            },
            visible: gpui::Bounds {
                origin: gpui::point(110, 20),
                size: gpui::size(300, 600),
            },
            scale: 1.5,
            radii: gpui::Corners::default(),
        };
        let args: Value = serde_json::from_str(&place_args(77, &placement, 12, true)).unwrap();
        assert_eq!(args["now"], true);
        assert_eq!(args["view"], "77");
        assert_eq!(args["seq"], "12");
        assert_eq!(
            [&args["x"], &args["y"], &args["width"], &args["height"]],
            [&json!(10), &json!(20), &json!(800), &json!(600)]
        );
        assert_eq!(
            [
                &args["clipX"],
                &args["clipY"],
                &args["clipWidth"],
                &args["clipHeight"]
            ],
            [&json!(100), &json!(0), &json!(300), &json!(600)]
        );
        assert_eq!(args["scale"], 1.5);
        assert!(args.get("radii").is_none(), "a square view says nothing");
        let popup = NativeViewFrame {
            radii: gpui::Corners {
                top_left: 12.0,
                top_right: 11.0,
                bottom_right: 10.0,
                bottom_left: 9.0,
            },
            ..placement
        };
        let args: Value = serde_json::from_str(&place_args(77, &popup, 13, false)).unwrap();
        assert_eq!(args["radii"], json!([12.0, 11.0, 10.0, 9.0]));
    }
}
