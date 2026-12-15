use nle_bridge::{
    cli::{Client, Options},
    ToolTier,
};
use serde_json::{json, Value};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse()?;
    if options.catalog {
        println!(
            "{}",
            nle_bridge::catalog::catalog_for(options.tier, options.contract_version)
        );
        return Ok(());
    }
    if options.health {
        let mut health = nle_bridge::health(options.tier);
        health["transport"] = "local-client-not-connected".into();
        println!("{health}");
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let response:Result<Value,Box<dyn std::error::Error>>=runtime.block_on(async{
        if let Some(locator)=&options.native{
            if options.tier!=ToolTier::Full{return Err("native media operations require --toolset full".into());}
            let request=nle_bridge::service::read_json(&options.root,locator)?;let service=options.service();
            if let Some(project)=request.get("projectLocator"){let open=service.handle(nle_bridge::request(json!(0),"core.project.open",json!({"locator":project})));if open.get("error").is_some(){return Ok(open);}}
            let engine=service.engine()?;let locator=request["locator"].as_str().unwrap_or("");
            let result=match request["operation"].as_str().unwrap_or(""){
                "probe"=>json!({"backend":if engine.ffmpeg.ffprobe.is_some(){"ffprobe"}else{"ffmpeg-diagnostic-degraded"},"probe":engine.ffmpeg.probe(&options.root,locator)?}),
                "prepare"=>engine.ffmpeg.prepare(&options.root,locator,request["maxWidth"].as_u64().map(u32::try_from).transpose()?)?,
                "analyzeAudio"=>{let hash=nle_media::hash_file(&options.root.resolve(locator)?)?;let probe=engine.ffmpeg.probe(&options.root,locator)?;let duration=nle_core::timeline::micros(&probe["durationMicros"])?;engine.analyze_audio(locator,&hash,duration,&nle_media::analysis::AudioAnalysisConfig::default())?},
                "bakeMotion"=>service.bake_motion(request["clipId"].as_str().ok_or("clipId required")?,serde_json::from_value(request["key"].clone())?,locator,request["variantId"].as_str(),request["video"]==true,request["expectedRevision"].as_u64().ok_or("expectedRevision required")?)?,
                "exportMatrix"=>{let jobs=service.start_exports(request["expectedRevision"].as_u64().ok_or("expectedRevision required")?,serde_json::from_value(request["exports"].clone())?)?;
                    let mut results=Vec::new();for id in jobs{loop{let status=service.export_status(&id)?;if matches!(status["state"].as_str(),Some("SUCCEEDED"|"FAILED")){results.push(status);break;}tokio::time::sleep(std::time::Duration::from_millis(25)).await;}}json!({"jobs":results})},
                _=>return Err("unknown native operation".into())
            };return Ok(json!({"result":result,"scope":"local-native"}));
        }
        let request=options.read_request()?;let id=request["id"].clone();
        let request=match options.outgoing(request){Ok(request)=>request,Err(fault)=>return Ok(nle_bridge::error(id,fault.code(),&fault.to_string(),json!({})))};
        let method=request["method"].as_str().unwrap_or("");
        let version=request.get("contractVersion").and_then(Value::as_str).and_then(nle_bridge::version).unwrap_or(options.contract_version);
        if !nle_bridge::catalog::allowed_for(options.tier,version,method){return Ok(nle_bridge::error(request["id"].clone(),-32601,"method not in selected toolset",json!({})));}
        if options.embedded{Ok(options.service().handle(request))}else{Ok(Client::new(&options).call(request).await?)}
    });
    let response = response?;
    println!("{response}");
    if response.get("error").is_some() {
        std::process::exit(2);
    }
    Ok(())
}
