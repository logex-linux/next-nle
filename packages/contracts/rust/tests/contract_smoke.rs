use next_nle_contracts::{
    CommandBody, CommandError, ContractVersion, EditorCommand, McpToolsetCatalog, Project,
    QualityAudit, RpcRequest, RpcResponse, ShotDefinition,
};

#[test]
fn project_fixture_deserializes() {
    let project: Project = serde_json::from_str(include_str!("../../fixtures/project.valid.json"))
        .expect("project fixture");
    assert_eq!(project.schema_version, "1.0.0");
    assert_eq!(project.canvases.len(), 3);
}

#[test]
fn project_v11_fixture_deserializes() {
    let project: Project =
        serde_json::from_str(include_str!("../../fixtures/project-v11.valid.json"))
            .expect("project v1.1 fixture");
    assert_eq!(project.schema_version, "1.1.0");
    assert_eq!(project.checkpoints.unwrap().len(), 2);
}

#[test]
fn command_and_conflict_fixtures_deserialize() {
    let command: EditorCommand =
        serde_json::from_str(include_str!("../../fixtures/command.valid.json"))
            .expect("command fixture");
    assert_eq!(command.expected_revision, 7);
    assert!(matches!(command.body, CommandBody::TransactionApply { .. }));

    let error: CommandError =
        serde_json::from_str(include_str!("../../fixtures/command-error.valid.json"))
            .expect("conflict fixture");
    assert!(matches!(error, CommandError::RevisionConflict { .. }));

    let undo: EditorCommand =
        serde_json::from_str(include_str!("../../fixtures/command-history.valid.json"))
            .expect("history fixture");
    assert!(matches!(undo.body, CommandBody::HistoryUndo));
}

#[test]
fn command_v11_preserves_every_clip_field_and_unknown_extension() {
    let command: EditorCommand =
        serde_json::from_str(include_str!("../../fixtures/command-v11.valid.json"))
            .expect("command v1.1 fixture");
    let CommandBody::TransactionApply { commands, .. } = command.body else {
        panic!("expected transaction");
    };
    let CommandBody::TimelineRippleInsert { clip, .. } = &commands[0] else {
        panic!("expected ripple insert");
    };
    let value = serde_json::to_value(clip).expect("serialize command clip");
    assert_eq!(value["sourceOutMicros"], "6000000");
    assert_eq!(value["playbackRate"]["numerator"], 1);
    assert_eq!(value["transform"]["width"], 0.6);
    assert_eq!(value["x-vendor-test"]["preserve"], true);
    assert!(value.get("pan").is_none());
    assert!(value.get("extra").is_none());
}

#[test]
fn rpc_fixtures_deserialize() {
    let _: RpcRequest = serde_json::from_str(include_str!("../../fixtures/rpc-request.valid.json"))
        .expect("rpc request");
    let _: RpcResponse =
        serde_json::from_str(include_str!("../../fixtures/rpc-response.valid.json"))
            .expect("rpc response");
    let catalog: McpToolsetCatalog =
        serde_json::from_str(include_str!("../../fixtures/rpc-catalog.valid.json"))
            .expect("rpc catalog");
    assert_eq!(catalog.tiers.full.len(), 16);

    let catalog_v11: McpToolsetCatalog =
        serde_json::from_str(include_str!("../../fixtures/rpc-catalog-v11.valid.json"))
            .expect("rpc catalog v1.1");
    assert_eq!(catalog_v11.schema_version, ContractVersion::V1_1_0);
    assert_eq!(catalog_v11.tiers.full.len(), 22);
    assert!(catalog_v11
        .tiers
        .full
        .contains(&next_nle_contracts::RpcMethod::MediaProbe));
}

#[test]
fn shot_and_quality_fixtures_deserialize() {
    let shot: ShotDefinition =
        serde_json::from_str(include_str!("../../fixtures/shot.valid.json")).expect("shot fixture");
    assert_eq!(shot.shot_id, "kinetic-hook-card");

    let audit: QualityAudit =
        serde_json::from_str(include_str!("../../fixtures/quality-audit.valid.json"))
            .expect("quality audit fixture");
    assert_eq!(audit.renderer.pipeline, "preview-frame-export-shared");
}
