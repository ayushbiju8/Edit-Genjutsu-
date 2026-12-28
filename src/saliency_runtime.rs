//! Optional pinned local U2-Netp evidence. No installation, network request,
//! provider credentials, or user instructions are sent to this helper.
use std::{path::{Path,PathBuf},process::Stdio,sync::atomic::{AtomicBool,Ordering},time::Duration};
use tokio::{io::AsyncReadExt,process::Command,time::{sleep,timeout}};
const MODEL_BYTES:u64=4_574_861;
const MODEL_SHA:&str=crate::saliency_fit::MODEL_SHA256;
const OUTPUT_CAP:usize=512*1024;
const CANCELLED:&str="Footage analysis cancelled";
fn regular(path:&Path,cap:u64,ext:Option<&str>)->Option<PathBuf>{
 if !path.is_absolute()||ext.is_some_and(|x|path.extension().and_then(|x|x.to_str())!=Some(x)){return None}
 let meta=std::fs::symlink_metadata(path).ok()?;if !meta.file_type().is_file()||meta.len()==0||meta.len()>cap{return None}
 path.canonicalize().ok()
}
fn model_matches(path:&Path)->bool{
 let Some(p)=regular(path,MODEL_BYTES,Some("onnx"))else{return false};
 if !std::fs::symlink_metadata(&p).is_ok_and(|m|m.len()==MODEL_BYTES){return false}
 let Ok(buf)=std::fs::read(p)else{return false};
 if buf.len()!=MODEL_BYTES as usize{return false}
 let d=ring::digest::digest(&ring::digest::SHA256,&buf);let sha=d.as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();sha==MODEL_SHA
}
async fn cancelled(cancel:&AtomicBool){while !cancel.load(Ordering::Relaxed){sleep(Duration::from_millis(100)).await;}}
async fn terminate(child:&mut tokio::process::Child){
 if let Some(id)=child.id(){
  #[cfg(unix)] if let Ok(pid)=i32::try_from(id){if pid>1{unsafe{libc::kill(-pid,libc::SIGKILL);}}}
  let _=child.start_kill();let _=timeout(Duration::from_secs(3),child.wait()).await;
 }
}
/// Returns bounded compact JSON, to be parsed by the independent proof
/// module. Paths derive from explicitly configured local operator settings
/// and a previously admitted original; no topic/metadata/credentials are
/// passed through. Cancellation and deadline stop the dedicated child group.
pub async fn infer(path:&Path,start_frames:u32,frames:u32,fps:u32,cancel:&AtomicBool)->Result<Result<Vec<u8>,&'static str>,String>{
 if cancel.load(Ordering::Relaxed){return Err(CANCELLED.into())}
 if !matches!(fps,24|25|30)||frames<(fps*3).div_ceil(2)||frames>fps*6||start_frames.checked_add(frames).is_none_or(|n|n>fps*31){return Ok(Err("invalid saliency interval"))}
 let (Some(py),Some(helper),Some(model))=(std::env::var_os("EG_SALIENCY_PYTHON"),std::env::var_os("EG_SALIENCY_HELPER"),std::env::var_os("EG_SALIENCY_MODEL"))else{return Ok(Err("optional local saliency model not configured"))};
 let (py,helper,model)=(PathBuf::from(py),PathBuf::from(helper),PathBuf::from(model));
 if py.canonicalize().ok().filter(|p|regular(p,128_000_000,None).is_some()).is_none()||regular(&helper,1_000_000,Some("py")).is_none()||!model_matches(&model){return Ok(Err("invalid local saliency model or helper configuration"))}
 let before=match std::fs::symlink_metadata(path){Ok(m) if m.file_type().is_file()=>m,_=>return Ok(Err("saliency original file unavailable"))};
 let Some(real)=regular(path,16*1024*1024,None)else{return Ok(Err("invalid saliency original file"))};
 let unchanged=|p:&Path|std::fs::symlink_metadata(p).is_ok_and(|m|crate::native_original::same_identity(&before,&m));
 if !unchanged(&real){return Ok(Err("saliency original changed before analysis"))}
 let mut cmd=Command::new(py);cmd.args(["-I","-B"]).arg(helper).arg("--source").arg(&real).arg("--model").arg(&model)
 .arg("--start").arg(format!("{:.6}",start_frames as f64/fps as f64)).arg("--duration").arg(format!("{:.6}",frames as f64/fps as f64));
 cmd.env_clear();for key in ["PATH","LD_LIBRARY_PATH","LANG","LC_ALL","SystemRoot"]{if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
 cmd.env("ORT_DISABLE_TELEMETRY","1").env("OMP_NUM_THREADS","2").env("MKL_NUM_THREADS","2").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
 #[cfg(unix)] cmd.process_group(0);
 let mut child=match cmd.spawn(){Ok(x)=>x,Err(_)=>return Ok(Err("optional saliency helper failed to start"))};
 let result={let task=async{
   let out=child.stdout.take().ok_or("missing saliency evidence")?;
   let mut bytes=Vec::new();out.take((OUTPUT_CAP+1)as u64).read_to_end(&mut bytes).await.map_err(|_|"invalid saliency evidence read")?;
   if bytes.len()>OUTPUT_CAP{return Err("saliency output exceeds limit")}
   if !child.wait().await.map_err(|_|"saliency subprocess incomplete")?.success(){return Err("saliency helper rejected source or timed out")}
   Ok(bytes)
  };tokio::select!{biased;_=cancelled(cancel)=>Err(CANCELLED.into()),v=timeout(Duration::from_secs(48),task)=>Ok(v.unwrap_or(Err("optional saliency deadline exceeded")))}
 };
 terminate(&mut child).await;
 if result.is_ok()&&(!unchanged(path)||!unchanged(&real)||!model_matches(&model)){return Ok(Err("saliency source or pinned model changed during inference"))}
 result
}
