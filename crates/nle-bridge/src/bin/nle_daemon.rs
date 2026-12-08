use nle_bridge::{
    cli::Options,
    transport::{serve_local, serve_tcp, Auth},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse()?;
    let service = options.service();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(async{
        let endpoint=options.endpoint.clone();let local_service=service.clone();let mut local=tokio::spawn(async move{serve_local(local_service,&endpoint).await});
        let mut tcp=if let Some(address)=options.tcp{let token=std::env::var(&options.token_env).map_err(|_|"configured token environment variable is missing")?;let auth=Auth::new(token)?;nle_bridge::transport::validate_tcp_address(address,options.allow_remote)?;let service=service.clone();let allow_remote=options.allow_remote;Some(tokio::spawn(async move{serve_tcp(service,address,auth,allow_remote).await}))}else{None};
        println!("{}",serde_json::json!({"status":"STARTING","service":"next-nle","endpoint":options.endpoint,"toolset":options.tier}));
        if let Some(tcp)=tcp.as_mut(){tokio::select!{result=&mut local=>{result??;},result=tcp=>{result??;},result=tokio::signal::ctrl_c()=>{result?;}}}else{tokio::select!{result=&mut local=>{result??;},result=tokio::signal::ctrl_c()=>{result?;}}}
        local.abort();if let Some(tcp)=tcp{tcp.abort();}Ok::<(),Box<dyn std::error::Error>>(())
    })
}
