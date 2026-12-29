//! Line-oriented adapter for scripts/calendar-eval/live.py. No calendars or live profiles.
#[path = "../src/desktop_chat/agent_loop/agenda/intent.rs"]
mod intent;
use serde_json::{Value, json};
use std::io::{self, BufRead};

fn main() {
    let now = "2027-01-04T09:30:00+09:00[Asia/Seoul]"
        .parse::<jiff::Zoned>()
        .unwrap();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let request: Value = serde_json::from_str(&line).unwrap();
        let mut row = json!({"limit_ms":intent::LIMIT.as_millis()});
        let offsets = if let Some(reply) = request["reply"].as_str() {
            match intent::classify(request["text"].as_str().unwrap(), reply) {
                Ok(range) => range,
                Err(()) => {
                    row["invalid"] = json!(true);
                    None
                }
            }
        } else {
            match intent::plan(request["text"].as_str().unwrap(), &now) {
                intent::Plan::Read(a, b) => Some((a, b)),
                intent::Plan::Skip => None,
                intent::Plan::Ask(prompt) => {
                    row["prompt"] = json!(prompt);
                    None
                }
            }
        };
        if let Some(pair) = offsets {
            let (start, end) = intent::range(&now, pair).unwrap();
            let day = |v: i64| {
                (v - now.start_of_day().unwrap().timestamp().as_millisecond()) / 86_400_000
            };
            row["days"] = json!([day(start), day(end) - 1]);
        }
        println!("{row}");
    }
}
