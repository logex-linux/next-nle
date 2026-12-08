use nle_bridge::{
    cli::{Client, Options},
    Service, ToolTier,
};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::{json, Value};
use std::{
    future::Future,
    io::Write,
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
fn cold(root: &ProjectRoot, name: &str, mcp: bool) -> Result<Value, Box<dyn std::error::Error>> {
    let binaries = std::env::var_os("NLE_BENCH_BIN_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or(std::env::current_exe()?.parent().unwrap().to_owned());
    let binary = binaries.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !binary.is_file() {
        return Err(format!("build release binaries first: {}", binary.display()).into());
    }
    let mut samples = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let mut command = Command::new(&binary);
        command
            .args([
                "--project-root",
                root.path().to_str().unwrap(),
                "--toolset",
                "core",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = if mcp {
            let mut child = command.stdin(Stdio::piped()).spawn()?;
            let payload = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"bench_perf","version":"1"}}});
            writeln!(child.stdin.take().unwrap(), "{payload}")?;
            child.wait_with_output()?
        } else {
            let request = nle_bridge::request(json!(1), "core.health", json!({}));
            command
                .args(["--embedded", "--json", &request.to_string()])
                .output()?
        };
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        if !output.status.success() {
            return Err(format!("{name} failed: {}", String::from_utf8(output.stderr)?).into());
        }
        let response: Value = serde_json::from_slice(&output.stdout)?;
        if mcp {
            assert_eq!(response["result"]["serverInfo"]["name"], "next-nle");
        } else {
            assert_eq!(response["result"]["mediaInitialized"], false);
        }
        samples.push(elapsed);
    }
    let mut result = super::summary(samples);
    result["definition"] = json!(if mcp {
        "new MCP process: spawn, initialize response, stdin EOF, successful exit"
    } else {
        "new CLI process: spawn, embedded core.health RPC response, successful exit"
    });
    result["osCache"] = json!("not flushed; process-cold, not machine-cold");
    Ok(result)
}
pub fn measure(root: &ProjectRoot) -> Result<Value, Box<dyn std::error::Error>> {
    let cli = cold(root, "nle-ctl", false)?;
    let mcp = cold(root, "nle-mcp", true)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let endpoint = nle_bridge::transport::default_endpoint(root);
    let service = Arc::new(Service::new(
        root.clone(),
        ToolTier::Core,
        MediaConfig::default(),
    ));
    let running = service.clone();
    let address = endpoint.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let server = runtime.spawn(async move {
        let serving = nle_bridge::transport::serve_local(running, &address);
        tokio::pin!(serving);
        let mut ready = Some(tx);
        std::future::poll_fn(move |cx| {
            let poll = serving.as_mut().poll(cx);
            if let Some(tx) = ready.take() {
                let result = match &poll {
                    std::task::Poll::Pending => Ok(()),
                    std::task::Poll::Ready(result) => {
                        Err(format!("listener terminated: {result:?}"))
                    }
                };
                let _ = tx.send(result);
            }
            poll
        })
        .await
    });
    rx.recv_timeout(Duration::from_secs(5))?
        .map_err(std::io::Error::other)?;
    let options = Options::parse_args(vec![
        "--project-root".into(),
        root.path().to_str().unwrap().into(),
        "--socket".into(),
        endpoint,
    ])?;
    let mut client = Client::new(&options);
    let mut rpc = Vec::new();
    for index in 0..210 {
        let start = Instant::now();
        let response = runtime.block_on(client.call(nle_bridge::request(
            json!(index),
            "core.health",
            json!({}),
        )))?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(response["result"]["mediaInitialized"], false);
        if index >= 10 {
            rpc.push(elapsed);
        }
    }
    let project: Value = serde_json::from_str(include_str!(
        "../../packages/contracts/fixtures/project.valid.json"
    ))?;
    let opened = runtime.block_on(client.call(nle_bridge::request(
        json!(1000),
        "core.project.open",
        json!({"project":project}),
    )))?;
    assert!(opened.get("result").is_some(), "{opened}");
    let mut batches = Vec::new();
    for index in 0..110 {
        let commands:Vec<_>=(0..100).map(|n|json!({"type":"project.patch","patch":{"operations":[{"op":"replace","path":"/tracks/0/name","value":format!("track {n}")}]}})).collect();
        let command = json!({"commandId":format!("cccccccc-cccc-4ccc-8ccc-{index:012x}"),"expectedRevision":index,"body":{"type":"transaction.apply","mode":"all_or_nothing","commands":commands}});
        let start = Instant::now();
        let result = runtime.block_on(client.call(nle_bridge::request(
            json!(2000 + index),
            "core.command.apply",
            json!({"command":command}),
        )))?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(result["result"]["revision"], index + 1, "{result}");
        if index >= 10 {
            batches.push(elapsed);
        }
    }
    drop(client);
    server.abort();
    runtime.block_on(async {
        let _ = server.await;
    });
    Ok(
        json!({"cliCold":cli,"mcpCold":mcp,"singleResidentRpc":super::summary(rpc),"batch100Rpc":super::summary(batches),"transport":if cfg!(windows){"same-user named pipe"}else{"same-user Unix Socket"},"warmup":10,"rpcDefinition":"resident core.health; framing, UTF-8 JSON, schema validation and IPC round trip included; media remains lazy"}),
    )
}
