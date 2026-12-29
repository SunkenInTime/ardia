use std::time::Duration;

use engine::{BrowserEngine, EngineError, EngineTabId};
use serde_json::{Value, json};
use state::WindowId;
use ui::host_data::HostTopics;
use ui::window::capture::{CaptureLookup, CaptureRect};

use crate::coordinator::AppCoordinator;

pub const TARGET_SCRIPT: &str = include_str!("../../assets/capture/target.js");
pub const CAPTURE_WORLD: &str = "ardia-capture";
pub const LOOKUP_DEADLINE: Duration = Duration::from_millis(1000);
pub const MOST_BLOCKS: usize = 12;
const FARTHEST: f64 = 100_000.0;

pub fn lookup_expression(point: (f32, f32), backing: f32) -> String {
    format!(
        "(() => {{ let result = null; const post = (kind, json) => {{ if (kind === \"result\") result = json; }}; ({TARGET_SCRIPT})({}, {}, {}); return result; }})()",
        f64::from(point.0),
        f64::from(point.1),
        f64::from(backing)
    )
}

fn number(value: &Value) -> Option<f32> {
    let number = value.as_f64()?;
    (number.is_finite() && number.abs() < FARTHEST).then_some(number as f32)
}

pub fn parse_blocks(reply: &str) -> Option<(Vec<CaptureRect>, Option<usize>)> {
    let value: Value = serde_json::from_str(reply).ok()?;
    let boxes = value.get("candidates")?.as_array()?;
    let mut blocks = Vec::new();
    let mut taken = Vec::new();
    for (index, entry) in boxes.iter().enumerate().take(MOST_BLOCKS) {
        let Some(parts) = entry.as_array().filter(|parts| parts.len() == 4) else {
            continue;
        };
        let Some(numbers) = parts.iter().map(number).collect::<Option<Vec<f32>>>() else {
            continue;
        };
        if numbers[2] <= 0.0 || numbers[3] <= 0.0 {
            continue;
        }
        taken.push(index);
        blocks.push(CaptureRect {
            x: numbers[0],
            y: numbers[1],
            w: numbers[2],
            h: numbers[3],
        });
    }
    let best = value
        .get("best")
        .and_then(Value::as_i64)
        .and_then(|best| usize::try_from(best).ok())
        .and_then(|best| taken.iter().position(|index| *index == best));
    Some((blocks, best))
}

async fn open_world(engine: &dyn BrowserEngine, tab: EngineTabId) -> Result<i64, EngineError> {
    let tree = engine
        .devtools_call(tab, "Page.getFrameTree", Some(json!({})), LOOKUP_DEADLINE)
        .await?;
    let frame = tree
        .pointer("/frameTree/frame/id")
        .and_then(Value::as_str)
        .ok_or_else(|| EngineError::BadReply("no main frame".into()))?
        .to_owned();
    let world = engine
        .devtools_call(
            tab,
            "Page.createIsolatedWorld",
            Some(json!({ "frameId": frame, "worldName": CAPTURE_WORLD, "grantUniveralAccess": false })),
            LOOKUP_DEADLINE,
        )
        .await?;
    world
        .get("executionContextId")
        .and_then(Value::as_i64)
        .ok_or_else(|| EngineError::BadReply("no isolated world".into()))
}

pub enum Looked {
    Answer(Option<String>, i64),
    TimedOut,
    Failed,
}

fn timed_out(problem: &EngineError) -> bool {
    problem.to_string().contains("timed out")
}

pub async fn look_up(
    engine: &dyn BrowserEngine,
    tab: EngineTabId,
    mut world: Option<i64>,
    code: &str,
) -> Looked {
    for _ in 0..2 {
        let context = match world.take() {
            Some(context) => context,
            None => match open_world(engine, tab).await {
                Ok(context) => context,
                Err(problem) if timed_out(&problem) => return Looked::TimedOut,
                Err(_) => return Looked::Failed,
            },
        };
        let answer = engine
            .devtools_call(
                tab,
                "Runtime.evaluate",
                Some(json!({ "expression": code, "contextId": context, "returnByValue": true, "silent": true })),
                LOOKUP_DEADLINE,
            )
            .await;
        match answer {
            Ok(answer) if answer.get("exceptionDetails").is_some() => {
                return Looked::Answer(None, context);
            }
            Ok(answer) => {
                let text = answer
                    .pointer("/result/value")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                return Looked::Answer(text, context);
            }
            Err(problem) if timed_out(&problem) => return Looked::TimedOut,
            Err(_) => {}
        }
    }
    Looked::Failed
}

impl AppCoordinator {
    pub(crate) fn capture_lookup_in(&self, window: &WindowId, ask: u64, point: (f32, f32)) {
        let Some((tab, world, backing)) = self.bridge.lock().capture.lookup_target(window) else {
            return;
        };
        let (Some(engine), Some(engine_tab)) = (self.engine(), self.engine_tab(&tab)) else {
            return;
        };
        let code = lookup_expression(point, backing);
        let me = self.weak();
        let window = window.clone();
        self.spawn(async move {
            let looked = look_up(engine.as_ref(), engine_tab, world, &code).await;
            let (lookup, world) = match looked {
                Looked::Answer(text, context) => {
                    let (blocks, best) = text.as_deref().and_then(parse_blocks).unwrap_or_default();
                    (
                        CaptureLookup {
                            ask,
                            point,
                            blocks,
                            best,
                            timed_out: false,
                        },
                        Some(context),
                    )
                }
                Looked::TimedOut => (
                    CaptureLookup {
                        ask,
                        point,
                        timed_out: true,
                        ..CaptureLookup::default()
                    },
                    world,
                ),
                Looked::Failed => (
                    CaptureLookup {
                        ask,
                        point,
                        ..CaptureLookup::default()
                    },
                    None,
                ),
            };
            let Some(me) = me.upgrade() else {
                return;
            };
            if me.bridge.lock().capture.answered(&window, lookup, world) {
                me.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_gives_its_blocks_and_the_best_one() {
        let (blocks, best) =
            parse_blocks(r#"{"candidates":[[1,2,3,4],[0,0,10,20]],"best":1}"#).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[1],
            CaptureRect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 20.0
            }
        );
        assert_eq!(best, Some(1));
    }

    #[test]
    fn a_hostile_reply_is_cut_down_to_what_makes_sense() {
        let (blocks, best) = parse_blocks(
            r#"{"candidates":[[1,2,3],[1,2,-3,4],["a",2,3,4],[1e300,0,1,1],[5,6,7,8]],"best":4}"#,
        )
        .unwrap();
        assert_eq!(
            blocks,
            vec![CaptureRect {
                x: 5.0,
                y: 6.0,
                w: 7.0,
                h: 8.0
            }]
        );
        assert_eq!(best, Some(0));
        let many = format!(
            "{{\"candidates\":[{}],\"best\":20}}",
            vec!["[0,0,1,1]"; 50].join(",")
        );
        let (blocks, best) = parse_blocks(&many).unwrap();
        assert_eq!(blocks.len(), MOST_BLOCKS);
        assert_eq!(best, None);
        assert!(parse_blocks("not json").is_none());
        assert!(parse_blocks(r#"{"candidates":"x"}"#).is_none());
    }

    #[test]
    fn the_expression_calls_the_target_script_with_the_point_and_the_scale() {
        let code = lookup_expression((10.5, 20.0), 2.0);
        assert!(code.contains("(10.5, 20, 2)"), "{code}");
        assert!(code.contains("return result"));
    }
}
