use nle_core::Editor;
use serde_json::{json, Value};
use std::time::Instant;
fn main() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap();
    let bodies: Vec<Value> = (0..100).map(|i| json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":format!("batch-{i}")}]}})).collect();
    let mut samples = Vec::new();
    for i in 0..210 {
        let mut editor = Editor::new(fixture.clone()).unwrap();
        let cmd = json!({"commandId":"99999999-9999-4999-8999-999999999999","expectedRevision":0,"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":bodies}});
        let start = Instant::now();
        editor.apply(cmd).unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(editor.revision(), 1);
        assert_eq!(editor.project()["name"], "batch-99");
        if i >= 10 {
            samples.push(elapsed);
        }
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "{}",
        json!({"metric":"batch_100_commands_ms","samples":samples.len(),"p50":samples[99],"p95":samples[189],"p99":samples[197],"max":samples[199],"profile":"release","platform":std::env::consts::OS,"arch":std::env::consts::ARCH})
    );
}
