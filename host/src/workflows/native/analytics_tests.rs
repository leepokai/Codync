use super::*;

#[test]
fn only_live_agent_progress_counts_as_handled() {
    let phase = json!({"type":"workflow_phase", "state":"progress"});
    let done = json!({"type":"workflow_agent", "state":"done"});
    let progress = json!({"type":"workflow_agent", "state":"progress"});
    assert_eq!(progress_outcome(&[]), None);
    assert_eq!(progress_outcome(&[phase.clone(), done.clone()]), None);
    assert_eq!(progress_outcome(&[phase, done, progress]), Some("progress_handled"));
}

#[test]
fn timing_reports_missing_before_recovered_and_ignores_cached_steps() {
    let done = json!({"type":"workflow_agent","state":"done","startedAt":100,"lastProgressAt":310});
    let missing = json!({"type":"workflow_agent","state":"error","startedAt":100});
    let cached = json!({"type":"workflow_agent","state":"done","cached":true});
    assert_eq!(timing_outcome(&[cached]), None);
    assert_eq!(timing_outcome(std::slice::from_ref(&done)), Some("duration_recovered"));
    assert_eq!(timing_outcome(&[done, missing]), Some("duration_missing"));
}
