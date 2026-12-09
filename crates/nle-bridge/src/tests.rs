use super::*;
use nle_core::schema::{contract, Contract, Validator};
use nle_media::{MediaConfig, ProjectRoot};

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/project.valid.json"
    ))
    .unwrap()
}
fn service(tier: ToolTier) -> Service {
    Service::new(
        ProjectRoot::new(std::env::current_dir().unwrap()).unwrap(),
        tier,
        MediaConfig {
            ffmpeg: Some("/deliberately-unavailable/ffmpeg".into()),
            ..MediaConfig::default()
        },
    )
}
fn call(service: &Service, method: &str, params: Value) -> Value {
    service.handle(request(json!(1), method, params))
}
fn rename(name: &str) -> Value {
    json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/name","value":name}]}})
}
fn command(revision: u64, body: Value) -> Value {
    json!({"commandId":format!("aaaaaaaa-aaaa-4aaa-8aaa-{revision:012x}"),"expectedRevision":revision,"body":body})
}

#[test]
fn tier_catalogs_have_only_approved_methods_and_real_parameter_schemas() {
    let approved: Value = serde_json::from_str(include_str!(
        "../../../packages/contracts/fixtures/rpc-catalog-v11.valid.json"
    ))
    .unwrap();
    for (tier, name) in [
        (ToolTier::Core, "core"),
        (ToolTier::Motion, "motion"),
        (ToolTier::Full, "full"),
    ] {
        let catalog = catalog::catalog(tier);
        contract(Contract::Rpc).validate(&catalog).unwrap();
        assert_eq!(catalog["schemaVersion"], "1.1.0");
        assert_eq!(
            catalog["tools"].as_array().unwrap().len(),
            approved["tiers"][name].as_array().unwrap().len()
        );
        for tool in catalog["tools"].as_array().unwrap() {
            let method = tool["method"].as_str().unwrap();
            assert!(approved["tiers"][name]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == method));
            assert_eq!(tool["inputSchema"], catalog::input_schema(method));
            Validator::new(tool["inputSchema"].clone()).unwrap();
        }
    }
    assert!(!catalog::allowed(ToolTier::Core, "media.probe"));
    assert!(!catalog::allowed(ToolTier::Motion, "core.command.apply"));
    assert!(catalog::allowed(
        ToolTier::Motion,
        "motion.composite.compile"
    ));
}

#[test]
fn invalid_arguments_and_legacy_recipe_bypass_are_rejected_without_media_initialization() {
    let service = service(ToolTier::Full);
    for (method, params) in [
        (
            "core.command.apply",
            json!({"command":{"body":{"type":"history.undo"}}}),
        ),
        (
            "core.command.apply",
            json!({"commandId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","expectedRevision":0,"recipe":{}}),
        ),
        (
            "core.timeline.inspect",
            json!({"timeMicros":"9223372036854775808"}),
        ),
        ("media.proxy.prepare", json!({"locator":"../escape.mp4"})),
        (
            "media.export.start",
            json!({"expectedRevision":0,"exports":[]}),
        ),
    ] {
        assert_eq!(
            call(&service, method, params)["error"]["code"],
            -32602,
            "{method}"
        );
    }
    let health = call(&service, "core.health", json!({}));
    assert_eq!(health["result"]["mediaInitialized"], false);
    assert_eq!(health["result"]["schemaVersion"], "1.1.0");
    let invalid = service
        .handle(json!({"jsonrpc":"2.0","id":1,"method":"core.health","params":{},"extra":true}));
    assert_eq!(invalid["error"]["code"], -32600);
}

#[test]
fn rpc_revision_conflict_has_expected_and_actual_and_does_not_overwrite() {
    let service = service(ToolTier::Core);
    assert!(
        call(&service, "core.project.open", json!({"project":fixture()}))
            .get("result")
            .is_some()
    );
    let applied = call(
        &service,
        "core.command.apply",
        json!({"command":command(0,rename("中文结果"))}),
    );
    assert_eq!(applied["result"]["revision"], 1);
    let stale = call(
        &service,
        "core.command.apply",
        json!({"command":command(0,rename("stale"))}),
    );
    let error = &stale["error"]["data"]["commandError"];
    assert_eq!(error["code"], "REVISION_CONFLICT");
    assert_eq!(error["data"]["expectedRevision"], 0);
    assert_eq!(error["data"]["actualRevision"], 1);
    contract(Contract::Command).validate(error).unwrap();
    assert_eq!(
        call(&service, "core.project.get", json!({}))["result"]["project"]["name"],
        "中文结果"
    );
    assert_eq!(
        call(&service, "core.health", json!({}))["result"]["mediaInitialized"],
        false
    );
}

#[test]
fn rpc_batch_commits_once_and_failed_nested_batch_has_coordinates_and_no_side_effects() {
    let service = service(ToolTier::Core);
    call(&service, "core.project.open", json!({"project":fixture()}));
    let bad = json!({"type":"transaction.apply","mode":"all_or_nothing","commands":[rename("must roll back"),{"type":"transaction.apply","mode":"all_or_nothing","commands":[{"type":"timeline.remove_clip","clipId":"00000000-0000-4000-8000-000000000001"}]}]});
    let error = call(
        &service,
        "core.command.apply",
        json!({"command":command(0,bad)}),
    );
    assert_eq!(
        error["error"]["data"]["commandError"]["code"],
        "TRANSACTION_CONFLICT"
    );
    assert_eq!(
        error["error"]["data"]["commandError"]["data"]["commandPath"],
        json!([1, 0])
    );
    assert_eq!(service.project_snapshot(None).unwrap().as_ref(), &fixture());
    let good = json!({"type":"transaction.apply","mode":"all_or_nothing","commands":[rename("first"),rename("last")]});
    assert_eq!(
        call(
            &service,
            "core.command.apply",
            json!({"command":command(0,good)})
        )["result"]["revision"],
        1
    );
    assert_eq!(service.project_snapshot(None).unwrap()["name"], "last");
    assert_eq!(
        call(
            &service,
            "core.command.undo",
            json!({"commandId":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","expectedRevision":1})
        )["result"]["revision"],
        2
    );
    assert_eq!(
        service.project_snapshot(None).unwrap()["name"],
        fixture()["name"]
    );
    assert_eq!(
        call(
            &service,
            "core.command.redo",
            json!({"commandId":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","expectedRevision":2})
        )["result"]["revision"],
        3
    );
    assert_eq!(service.project_snapshot(None).unwrap()["name"], "last");
}

#[test]
fn composite_compile_is_deterministic_revision_checked_and_read_only() {
    let service = service(ToolTier::Full);
    call(&service, "core.project.open", json!({"project":fixture()}));
    let params = json!({"commandId":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","expectedRevision":0,"recipe":{"type":"word_captions","trackId":fixture()["tracks"][2]["id"],"language":"zh-CN","words":[{"text":"确定性","startMicros":"4000000","endMicros":"4500000"}]}});
    let first = call(&service, "motion.composite.compile", params.clone());
    assert!(first.get("result").is_some(), "{first}");
    assert_eq!(
        first,
        call(&service, "motion.composite.compile", params.clone())
    );
    assert_eq!(service.project_snapshot(None).unwrap()["revision"], 0);
    assert_eq!(first["result"]["executed"], false);
    let command = first["result"]["command"].clone();
    assert_eq!(command["body"]["type"], "transaction.apply");
    assert_eq!(
        call(&service, "core.command.apply", json!({"command":command}))["result"]["revision"],
        1
    );
    let stale = call(&service, "motion.composite.compile", params);
    assert_eq!(
        stale["error"]["data"]["commandError"]["code"],
        "REVISION_CONFLICT"
    );
}

#[test]
fn remote_transport_requires_an_explicit_cli_opt_in() {
    let options = cli::Options::parse_args(vec![
        "--tcp".into(),
        "192.0.2.1:4000".into(),
        "--allow-remote".into(),
    ]);
    assert!(
        options.is_ok(),
        "approved explicit remote opt-in must be recognized"
    );
    assert!(options.unwrap().allow_remote);
    assert!(cli::Options::parse_args(vec!["--tcp".into(), "192.0.2.1:4000".into()]).is_err());
    for address in ["0.0.0.0:4000", "[::]:4000", "224.0.0.1:4000"] {
        assert!(transport::validate_tcp_address(address.parse().unwrap(), true).is_err());
    }
    assert!(transport::validate_tcp_address("127.0.0.1:4000".parse().unwrap(), false).is_ok());
    assert!(transport::validate_tcp_address("192.0.2.1:4000".parse().unwrap(), true).is_ok());
    for token in [
        "".to_owned(),
        "x".repeat(31),
        "x".repeat(129),
        "汉".repeat(32),
    ] {
        assert!(transport::Auth::new(token).is_err());
    }
}

#[tokio::test]
async fn framed_authenticated_connection_is_resident_and_never_exposes_the_token() {
    let service = std::sync::Arc::new(service(ToolTier::Core));
    let auth = transport::Auth::new("x".repeat(32)).unwrap();
    assert!(auth.matches(&"x".repeat(32)));
    assert!(!auth.matches(&"y".repeat(32)));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(transport::serve_peer(server, service, Some(auth)));
    for id in 1..=3 {
        let request = request(
            json!(id),
            "core.health",
            json!({"authToken":"x".repeat(32)}),
        );
        transport::write_frame(&mut client, &request).await.unwrap();
        let response = transport::read_frame(&mut client).await.unwrap().unwrap();
        assert_eq!(response["id"], id);
        assert_eq!(response["result"]["schemaVersion"], "1.1.0");
        assert!(!response.to_string().contains("authToken"));
    }
    transport::write_frame(
        &mut client,
        &request(json!(4), "core.health", json!({"authToken":"y".repeat(32)})),
    )
    .await
    .unwrap();
    assert_eq!(
        transport::read_frame(&mut client).await.unwrap().unwrap()["error"]["code"],
        -32001
    );
    assert!(transport::read_frame(&mut client).await.unwrap().is_none());
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn framing_rejects_oversize_invalid_utf8_and_truncated_bodies() {
    use tokio::io::AsyncWriteExt;
    let (mut writer, mut reader) = tokio::io::duplex(32);
    writer.write_u32((MAX_RPC_BYTES + 1) as u32).await.unwrap();
    assert_eq!(
        transport::read_frame(&mut reader).await.unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    let (mut writer, mut reader) = tokio::io::duplex(32);
    writer.write_u32(1).await.unwrap();
    writer.write_all(&[255]).await.unwrap();
    assert_eq!(
        transport::read_frame(&mut reader).await.unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    let (mut writer, mut reader) = tokio::io::duplex(32);
    writer.write_u32(3).await.unwrap();
    writer.write_all(b"{").await.unwrap();
    drop(writer);
    assert_eq!(
        transport::read_frame(&mut reader).await.unwrap_err().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
}
