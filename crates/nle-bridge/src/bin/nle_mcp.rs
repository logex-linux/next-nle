use nle_bridge::cli::{Client, Options};
use nle_core::schema::Validator;
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse()?;
    let catalog = nle_bridge::catalog::catalog(options.tier);
    if options.catalog {
        println!("{catalog}");
        return Ok(());
    }
    let service = options.embedded.then(|| options.service());
    let mut client = Client::new(&options);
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
            "initialize" => {
                let version = match request["params"]["protocolVersion"].as_str() {
                    Some("2025-03-26") => "2025-03-26",
                    _ => "2024-11-05",
                };
                json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"next-nle","version":env!("CARGO_PKG_VERSION")}}})
            }
            "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
            "tools/list" => {
                let tools:Vec<_>=catalog["tools"].as_array().unwrap().iter().map(|t|json!({"name":t["name"],"description":t["description"],"inputSchema":t["inputSchema"]})).collect();
                json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools}})
            }
            "tools/call" => {
                if let Some(tool) = catalog["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["name"] == request["params"]["name"])
                {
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
                            let call = nle_bridge::request(
                                id.clone(),
                                tool["method"].as_str().unwrap(),
                                args,
                            );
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
                } else {
                    nle_bridge::error(id, -32601, "tool not in selected toolset", json!({}))
                }
            }
            _ => nle_bridge::error(id, -32601, "unknown MCP method", json!({})),
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}
