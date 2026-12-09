use crate::{Service, ToolTier};
use nle_media::{MediaConfig, ProjectRoot};
use serde_json::Value;
use std::{io, sync::Arc};
use tokio::io::{AsyncRead, AsyncWrite};
pub trait Channel: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Channel for T {}
pub struct Options {
    pub root: ProjectRoot,
    pub tier: ToolTier,
    pub endpoint: String,
    pub tcp: Option<std::net::SocketAddr>,
    pub allow_remote: bool,
    pub embedded: bool,
    pub catalog: bool,
    pub health: bool,
    pub input: Option<String>,
    pub json: Option<String>,
    pub native: Option<String>,
    pub token_env: String,
}
impl Options {
    pub fn parse() -> Result<Self, Box<dyn std::error::Error>> {
        let args = std::env::args_os()
            .skip(1)
            .map(|s| s.into_string().map_err(|_| "arguments must be UTF-8"))
            .collect::<Result<Vec<_>, _>>()?;
        Self::parse_args(args)
    }
    pub fn parse_args(args: Vec<String>) -> Result<Self, Box<dyn std::error::Error>> {
        let mut root = std::env::current_dir()?;
        let mut tier = ToolTier::Core;
        let mut endpoint = None;
        let mut tcp = None;
        let mut allow_remote = false;
        let mut embedded = false;
        let mut catalog = false;
        let mut health = false;
        let mut input = None;
        let mut json = None;
        let mut native = None;
        let mut token_env = "NLE_RPC_TOKEN".to_owned();
        let mut i = 0;
        while i < args.len() {
            let option = args[i].clone();
            let mut value = || {
                i += 1;
                args.get(i).cloned().ok_or("missing option value")
            };
            match option.as_str(){
            "--project-root"=>root=value()?.into(),"--toolset"=>tier=crate::tier(&value()?)?,"--socket"=>endpoint=Some(value()?),"--tcp"=>tcp=Some(value()?.parse()?),"--allow-remote"=>allow_remote=true,"--token-env"=>token_env=value()?,"--embedded"=>embedded=true,"--catalog"=>catalog=true,"--health"=>health=true,"--request"=>input=Some(value()?),"--json"=>json=Some(value()?),"--native"=>native=Some(value()?),"--help"|"-h"=>return Err("options: --project-root PATH --socket ENDPOINT --toolset core|motion|full --tcp LOOPBACK:PORT --token-env NAME --embedded --catalog --health --request LOCATOR|- --json JSON --native LOCATOR".into()),_=>return Err("unknown command-line option".into())}
            i += 1;
        }
        if let Some(address) = tcp {
            crate::transport::validate_tcp_address(address, allow_remote)?;
        }
        let root = ProjectRoot::new(root)?;
        let endpoint = endpoint.unwrap_or_else(|| crate::transport::default_endpoint(&root));
        Ok(Self {
            root,
            tier,
            endpoint,
            tcp,
            allow_remote,
            embedded,
            catalog,
            health,
            input,
            json,
            native,
            token_env,
        })
    }
    pub fn service(&self) -> Arc<Service> {
        Arc::new(Service::new(
            self.root.clone(),
            self.tier,
            MediaConfig {
                ffmpeg: std::env::var_os("NLE_FFMPEG").map(Into::into),
                ffprobe: std::env::var_os("NLE_FFPROBE").map(Into::into),
                ..MediaConfig::default()
            },
        ))
    }
    pub fn read_request(&self) -> Result<Value, Box<dyn std::error::Error>> {
        if let Some(json) = &self.json {
            if json.len() > crate::MAX_RPC_BYTES {
                return Err("request exceeds size budget".into());
            }
            return Ok(serde_json::from_str(json)?);
        }
        match self.input.as_deref() {
            Some("-") => {
                use std::io::Read;
                let mut data = Vec::new();
                std::io::stdin()
                    .take(crate::MAX_RPC_BYTES as u64 + 1)
                    .read_to_end(&mut data)?;
                if data.len() > crate::MAX_RPC_BYTES {
                    return Err("request exceeds size budget".into());
                }
                Ok(serde_json::from_slice(&data)?)
            }
            Some(path) => Ok(crate::service::read_json(&self.root, path)?),
            None => Err("supply --json or --request; --health is local client health".into()),
        }
    }
}
pub struct Client {
    endpoint: String,
    tcp: Option<std::net::SocketAddr>,
    allow_remote: bool,
    token_env: String,
    stream: Option<Box<dyn Channel>>,
}
impl Client {
    pub fn new(options: &Options) -> Self {
        Self {
            endpoint: options.endpoint.clone(),
            tcp: options.tcp,
            allow_remote: options.allow_remote,
            token_env: options.token_env.clone(),
            stream: None,
        }
    }
    pub async fn call(&mut self, mut request: Value) -> io::Result<Value> {
        nle_core::schema::contract(nle_core::schema::Contract::Rpc)
            .definition("RpcRequest", &request)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let token = if self.tcp.is_some() {
            let token = std::env::var(&self.token_env).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "configured token environment variable is missing",
                )
            })?;
            crate::transport::Auth::new(token.clone())?;
            Some(token)
        } else {
            None
        };
        if self.stream.is_none() {
            let stream: Box<dyn Channel> = if let Some(address) = self.tcp {
                crate::transport::validate_tcp_address(address, self.allow_remote)?;
                let stream = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    tokio::net::TcpStream::connect(address),
                )
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RPC connect deadline"))??;
                stream.set_nodelay(true)?;
                Box::new(stream)
            } else {
                Box::new(
                    tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        crate::transport::connect_local(&self.endpoint),
                    )
                    .await
                    .map_err(|_| {
                        io::Error::new(io::ErrorKind::TimedOut, "IPC connect deadline")
                    })??,
                )
            };
            self.stream = Some(stream);
        }
        if let Some(token) = token {
            request["params"]["authToken"] = token.into();
        }
        let stream = self.stream.as_mut().unwrap();
        crate::transport::write_frame(stream, &request).await?;
        let response = crate::transport::read_frame(stream).await?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "resident service disconnected",
            )
        })?;
        if response["id"] != request["id"] && response["error"]["code"] != -32001 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "RPC response id mismatch",
            ));
        }
        Ok(response)
    }
}
