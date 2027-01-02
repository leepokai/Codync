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
