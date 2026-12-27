// Bounded strict-export transport: one frame POST in flight and at most
// one next-frame JPEG prepared. Rendering is always serial. Only transport
// acknowledgement overlaps the next capture; source timing and compositor
// proof are exclusively the existing strict capture implementation.
export async function streamExportFrames({frames,capture,post,isCancelled,onAck,abort}) {
 if(!Number.isSafeInteger(frames)||frames<1)throw Error('Invalid export frame count');
 let pending=null;
 const check=()=>{if(isCancelled())throw Error('Export cancelled')};
 const settle=async()=>{
  if(!pending)return;
  const current=pending;
  const result=await current.promise;
  pending=null;
  if(!result.ok)throw result.error;
  if(result.value?.next!==current.index+1)throw Error('Unexpected export frame acknowledgement');
  check();
  await onAck(current.index+1);
  check();
 };
 const send=(index,blob)=>{
  const job={index,result:null,promise:null};
  pending=job;
  // Install rejection handling immediately. A POST can fail while the
  // next strict render is still running; never issue another POST then.
  let request;
  try{request=post(index,blob)}catch(error){request=Promise.reject(error)}
  job.promise=Promise.resolve(request).then(
   value=>({ok:true,value}),error=>({ok:false,error})
  ).then(result=>{job.result=result;return result});
 };
 try{
  for(let i=0;i<frames;i++){
   check();
   if(pending?.result&&!pending.result.ok)await settle();
   // The previous JPEG is immutable after the toBlob callback. The
   // canvas is not reused until this frame's own capture has finished.
   let blob=await capture(i);
   if(!blob)throw Error('Frame encoding failed');
   check();
   await settle(); // strict monotonic POST order, never two concurrent writes
   check();
   send(i,blob);
   blob=null;
  }
  await settle(); // finish only after the final frame was accepted
 }catch(error){
  // Abort the native stream before awaiting a potentially backpressured
  // frame. No later prepared frame is sent and no frame is retried.
  try{await abort()}catch{}
  if(pending){await pending.promise;pending=null}
  throw error;
 }
}
