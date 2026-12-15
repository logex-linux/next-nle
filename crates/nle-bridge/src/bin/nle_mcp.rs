use nle_bridge::cli::{Client, Options};
use nle_bridge::{catalog, Surface};
use nle_core::schema::{contract, Contract, Validator};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse()?;
    if options.catalog {
        println!(
            "{}",
            catalog::catalog_for(options.tier, options.contract_version)
        );
        return Ok(());
    }
    let service = options.embedded.then(|| options.service());
    let mut client = Client::new(&options);
    // The negotiated surface starts at the legacy 1.1.0 catalog and only an explicit,
    // supported `initialize.params.contractVersion` may move it. Until then `tools/call`
    // sends no `contractVersion` at all, which is exactly the legacy surface the service
    // resolves from an omitted version.
    let mut surface = Surface::LEGACY;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut output = std::io::stdout().lock();
    loop {
        let mut bytes = Vec::new();
        input
            .by_ref()
            .take(nle_bridge::MAX_RPC_BYTES as u64 + 1)
            .read_until(b'\n', &mut bytes)?;
        if bytes.is_empty() {
            break;
        }
        if bytes.len() > nle_bridge::MAX_RPC_BYTES {
            return Err("MCP line exceeds size budget".into());
        }
        let request: Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(_) => {
                writeln!(
                    output,
                    "{}",
                    nle_bridge::error(json!(0), -32700, "invalid UTF-8 JSON", json!({}))
                )?;
                output.flush()?;
                continue;
            }
        };
        let Some(id) = request.get("id").cloned() else {
            continue;
        };
        let response = match request["method"].as_str().unwrap_or("") {
            "initialize" => match negotiate(&request["params"]) {
                Err(failure) => nle_bridge::error(id, -32601, &failure, json!({})),
                Ok(negotiated) => {
                    surface = negotiated;
                    let version = match request["params"]["protocolVersion"].as_str() {
                        Some("2025-03-26") => "2025-03-26",
                        _ => "2024-11-05",
                    };
                    json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"next-nle","version":env!("CARGO_PKG_VERSION")}}})
                }
            },
            "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            "tools/list" => {
                let tools:Vec<_>=tools(options.tier, surface).iter().map(|t|json!({"name":t["name"],"description":t["description"],"inputSchema":t["inputSchema"],"outputSchema":t["outputSchema"]})).collect();
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools}})
            }
            "tools/call" => {
                let tool = tools(options.tier, surface)
                    .into_iter()
                    .find(|t| t["name"] == request["params"]["name"]);
                match tool {
                    None => {
                        nle_bridge::error(id, -32601, "tool not in selected toolset", json!({}))
                    }
                    Some(tool) => {
                        let args = request["params"]
                            .get("arguments")
                            .cloned()
                            .unwrap_or(json!({}));
                        match Validator::new(tool["inputSchema"].clone())
                            .and_then(|v| v.validate(&args))
                        {
                            Err(e) => nle_bridge::error(
                                id,
                                -32602,
                                "invalid tool arguments",
                                json!({"cause":e}),
                            ),
                            Ok(()) => {
                                // A negotiated surface is named explicitly on the internal
                                // request. An unnegotiated (legacy) server injects nothing, so
                                // the service keeps the frozen 1.1 request and result
                                // envelopes; only an explicit `initialize` moves the surface.
                                let mut call = nle_bridge::request(
                                    id.clone(),
                                    tool["method"].as_str().unwrap(),
                                    args,
                                );
                                if surface.explicit {
                                    call["contractVersion"] = json!(surface.version.as_str());
                                }
                                let result = if let Some(service) = &service {
                                    service.handle(call)
                                } else {
                                    runtime.block_on(client.call(call))?
                                };
                                let failed = result.get("error").is_some();
                                let body = if failed {
                                    result["error"].clone()
                                } else {
                                    result["result"].clone()
                                };
                                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":serde_json::to_string(&body)?}],"structuredContent":body,"isError":failed}})
                            }
                        }
                    }
                }
            }
            _ => nle_bridge::error(id, -32601, "unknown MCP method", json!({})),
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}

/// The tool list of the negotiated surface.
fn tools(tier: nle_bridge::ToolTier, surface: Surface) -> Vec<Value> {
    catalog::catalog_for(tier, surface.version)["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Resolve the MCP contract negotiation. An omitted version keeps the legacy surface; an
/// unsupported one fails without moving the negotiated catalog.
fn negotiate(params: &Value) -> Result<Surface, String> {
    let surface = match params.get("contractVersion") {
        None => Surface::LEGACY,
        Some(value) => match value.as_str().and_then(nle_bridge::version) {
            Some(version) => Surface::explicit(version),
            None => return Err("unsupported contract version".into()),
        },
    };
    let mut normalized = params.clone();
    normalized["contractVersion"] = json!(surface.version.as_str());
    contract(Contract::Rpc)
        .definition("McpInitializeParams", &normalized)
        .map_err(|e| format!("invalid initialize params: {e}"))?;
    Ok(surface)
}
