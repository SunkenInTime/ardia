use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureFrame {
    pub frame: u64,
    pub width: u32,
    pub height: u32,
    pub points_width: f64,
    pub points_height: f64,
    pub bgra: Vec<u8>,
}

impl CaptureFrame {
    pub fn is_whole(&self) -> bool {
        self.frame > 0
            && self.width > 0
            && self.height > 0
            && self.bgra.len() == self.width as usize * self.height as usize * 4
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub points_width: f64,
    pub points_height: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
    pub copied: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_whole_only_with_every_pixel() {
        let frame = CaptureFrame {
            frame: 1,
            width: 2,
            height: 2,
            bgra: vec![0; 16],
            ..CaptureFrame::default()
        };
        assert!(frame.is_whole());
        assert!(
            !CaptureFrame {
                bgra: vec![0; 15],
                ..frame
            }
            .is_whole()
        );
        assert!(!CaptureFrame { frame: 0, ..frame }.is_whole());
    }

    #[test]
    fn an_area_crosses_the_bridge_in_camel_case() {
        let area = CaptureArea {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
            points_width: 5.0,
            points_height: 6.0,
        };
        let text = serde_json::to_string(&area).unwrap();
        assert!(text.contains("\"pointsWidth\":5.0") && text.contains("\"pointsHeight\":6.0"));
    }
}
