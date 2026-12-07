use next_nle_contracts::{CommandBody, EditorCommand};
use serde_json::json;

#[test]
fn editor_command_requires_expected_revision_at_the_type_boundary() {
    let command: EditorCommand = serde_json::from_value(json!({
        "commandId": "99999999-9999-4999-8999-999999999999",
        "expectedRevision": 7,
        "body": { "type": "timeline.remove_clip", "clipId": "55555555-5555-4555-8555-555555555555" }
    }))
    .expect("valid EditorCommand");

    assert_eq!(command.expected_revision, 7);
    assert!(matches!(
        command.body,
        CommandBody::TimelineRemoveClip { .. }
    ));
}

#[test]
fn revision_conflict_is_a_typed_contract_error() {
    let error: next_nle_contracts::CommandError = serde_json::from_value(json!({
        "code": "REVISION_CONFLICT",
        "message": "stale revision",
        "data": { "expectedRevision": 7, "actualRevision": 8 },
        "retryable": false
    }))
    .expect("valid conflict error");

    assert!(matches!(
        error,
        next_nle_contracts::CommandError::RevisionConflict { .. }
    ));
}
