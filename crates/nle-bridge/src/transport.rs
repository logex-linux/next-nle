use crate::{Service, MAX_RPC_BYTES};
use serde_json::{json, Value};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Clone)]
pub struct Auth(Arc<str>);
impl Auth {
    pub fn new(token: String) -> io::Result<Self> {
        if token.len() < 32 || token.len() > 128 || !token.is_ascii() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "RPC token must be 32..128 ASCII bytes",
            ));
        }
        Ok(Self(token.into()))
    }
    pub fn matches(&self, token: &str) -> bool {
        let mut diff = self.0.len() ^ token.len();
        for (i, b) in self.0.bytes().enumerate() {
            diff |= usize::from(b ^ token.as_bytes().get(i).copied().unwrap_or(0));
        }
        diff == 0
    }
}
pub fn default_endpoint(root: &nle_media::ProjectRoot) -> String {
    let hash = nle_media::digest(root.path().to_str().unwrap().as_bytes());
    #[cfg(unix)]
    {
        let uid = unsafe { libc::geteuid() };
        std::env::temp_dir()
            .join(format!("next-nle-{uid}-{}", &hash[..16]))
            .join("bridge.sock")
            .to_str()
            .unwrap()
            .into()
    }
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\next-nle-{}", &hash[..16])
    }
}
pub async fn read_frame(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Value>> {
    let size = match tokio::time::timeout(Duration::from_secs(300), stream.read_u32())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "idle RPC connection deadline"))?
    {
        Ok(n) => n as usize,
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    };
    if size == 0 || size > MAX_RPC_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "RPC frame outside size budget",
        ));
    }
    let mut bytes = vec![0; size];
    tokio::time::timeout(Duration::from_secs(30), stream.read_exact(&mut bytes))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RPC body deadline"))??;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
pub async fn write_frame(stream: &mut (impl AsyncWrite + Unpin), value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_RPC_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "RPC response exceeds size budget",
        ));
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        stream.write_u32(bytes.len() as u32).await?;
        stream.write_all(&bytes).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RPC write deadline"))?
}
pub async fn serve_peer(
    mut stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    service: Arc<Service>,
    auth: Option<Auth>,
) -> io::Result<()> {
    let mut authenticated = auth.is_none();
    loop {
        let next = if authenticated {
            read_frame(&mut stream).await?
        } else {
            tokio::time::timeout(Duration::from_secs(5), read_frame(&mut stream))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "authentication deadline"))??
        };
        let Some(mut request) = next else {
            break;
        };
        if let Some(auth) = &auth {
            let token = request["params"]["authToken"].as_str().unwrap_or("");
            if !auth.matches(token) {
                write_frame(
                    &mut stream,
                    &crate::error(json!(0), -32001, "authentication failed", json!({})),
                )
                .await?;
                return Ok(());
            }
            authenticated = true;
            if let Some(params) = request["params"].as_object_mut() {
                params.remove("authToken");
            }
        }
        let svc = service.clone();
        let response = tokio::task::spawn_blocking(move || svc.handle(request))
            .await
            .map_err(io::Error::other)?;
        write_frame(&mut stream, &response).await?;
    }
    Ok(())
}
#[cfg(unix)]
pub async fn connect_local(endpoint: &str) -> io::Result<tokio::net::UnixStream> {
    let stream = tokio::net::UnixStream::connect(endpoint).await?;
    if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC server belongs to another user",
        ));
    }
    Ok(stream)
}
#[cfg(windows)]
pub async fn connect_local(
    endpoint: &str,
) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    if !endpoint.starts_with(r"\\.\pipe\next-nle-") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "only local next-nle named pipes are accepted",
        ));
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match ClientOptions::new().open(endpoint) {
            Ok(pipe) => {
                crate::windows_identity::verify_server(&pipe)?;
                return Ok(pipe);
            }
            Err(e) if e.raw_os_error() == Some(231) && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(10)).await
            }
            Err(e) => return Err(e),
        }
    }
}
#[cfg(unix)]
pub async fn serve_local(service: Arc<Service>, endpoint: &str) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let path = std::path::Path::new(endpoint);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "IPC directory required"))?;
    if !parent.exists() {
        std::fs::DirBuilder::new().mode(0o700).create(parent)?;
    }
    let meta = std::fs::symlink_metadata(parent)?;
    if meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.permissions().mode() & 0o777 != 0o700
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC directory must be owned by this user with mode 0700",
        ));
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    struct Cleanup(std::path::PathBuf, u64);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if std::fs::symlink_metadata(&self.0).is_ok_and(|m| m.ino() == self.1) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
    }
    let _cleanup = Cleanup(path.to_owned(), std::fs::symlink_metadata(path)?.ino());
    let permits = Arc::new(tokio::sync::Semaphore::new(8));
    loop {
        let permit = permits
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let (stream, _) = listener.accept().await?;
        if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
            continue;
        }
        let service = service.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = serve_peer(stream, service, None).await {
                eprintln!("IPC connection closed: {e}");
            }
        });
    }
}
#[cfg(windows)]
pub async fn serve_local(service: Arc<Service>, endpoint: &str) -> io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;
    if !endpoint.starts_with(r"\\.\pipe\next-nle-") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid local named pipe",
        ));
    }
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(endpoint)?;
    let permits = Arc::new(tokio::sync::Semaphore::new(8));
    loop {
        server.connect().await?;
        let connected = server;
        server = ServerOptions::new()
            .reject_remote_clients(true)
            .create(endpoint)?;
        if let Err(e) = crate::windows_identity::verify_client(&connected) {
            eprintln!("IPC peer rejected: {e}");
            continue;
        }
        let permit = permits
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let service = service.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = serve_peer(connected, service, None).await {
                eprintln!("IPC connection closed: {e}");
            }
        });
    }
}
pub fn validate_tcp_address(address: std::net::SocketAddr, allow_remote: bool) -> io::Result<()> {
    if address.ip().is_unspecified() || address.ip().is_multicast() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "RPC requires an explicit unicast address; wildcard binds are disabled",
        ));
    }
    if !address.ip().is_loopback() && !allow_remote {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied,"non-loopback RPC is disabled by default; explicit --allow-remote and Token authentication are required"));
    }
    Ok(())
}
pub async fn serve_tcp(
    service: Arc<Service>,
    address: std::net::SocketAddr,
    auth: Auth,
    allow_remote: bool,
) -> io::Result<()> {
    validate_tcp_address(address, allow_remote)?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let permits = Arc::new(tokio::sync::Semaphore::new(8));
    loop {
        let permit = permits
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let (stream, _) = listener.accept().await?;
        stream.set_nodelay(true)?;
        let service = service.clone();
        let auth = auth.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = serve_peer(stream, service, Some(auth)).await {
                eprintln!("RPC connection closed: {e}");
            }
        });
    }
}
