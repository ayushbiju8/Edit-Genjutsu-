// One transition belongs to the incoming Scene. A dip does not overlap source
// playback, shift scene timing, or modify any clip's opacity keys.
const modes={cut:'Cut',dip_black:'Dip to black',dip_white:'Dip to white',wipe_left:'Wipe left',push_up:'Push up',split_reveal:'Split reveal'};
export const isCompositeTransition=b=>!!b&&['wipe_left','push_up','split_reveal'].includes(b.kind);
export const transitionOf=c=>c?.transition||{kind:'cut',frames:0};
export function sceneBoundary(project,c,requested=transitionOf(c)){
 if(!project||c?.track!=='Scenes'||!Object.hasOwn(modes,requested.kind)||requested.kind==='cut')return null;
 const fps=project.fps,frame=t=>Math.round(t*fps),exact=t=>Math.abs(t*fps-frame(t))<1e-4;
 if(!exact(c.start)||!exact(c.start+c.duration))return null;
 const cut=frame(c.start),end=frame(c.start+c.duration);
 const scenes=project.clips.filter(x=>x.track==='Scenes'&&x.id!==c.id);
 const incoming=scenes.filter(x=>exact(x.start+x.duration)&&frame(x.start+x.duration)===cut);
 if(incoming.length!==1)return null;
 const prev=incoming[0];if(!exact(prev.start))return null;
 const half=Math.min(60,Math.floor(requested.frames),Math.floor((cut-frame(prev.start))/2),Math.floor((end-cut)/2));
 if(!(half>=1))return null;
 // Ambiguous overlapping scenes cannot silently substitute a different scene.
 if(scenes.some(x=>x.id!==prev.id&&x.start*fps<cut+half-1e-4&&(x.start+x.duration)*fps>cut-half+1e-4))return null;
 return {cut,half,kind:requested.kind,color:requested.kind==='dip_white'?'#ffffff':'#000000'};
}
export function transitionAt(project,t){
 const f=Math.round(t*project.fps);
 for(const c of project.clips){
  const b=sceneBoundary(project,c);
  if(!b)continue;
  const distance=Math.abs(f-b.cut);
  if(distance<b.half){if(isCompositeTransition(b)){const q=(f-b.cut+b.half)/(2*b.half);return {...b,phase:q*q*(3-2*q),frame:f}}return {...b,alpha:1-distance/b.half};}
 }
 return null;
}
export function drawSceneTransition(ctx,canvas,project,t){
 const b=transitionAt(project,t);if(!b||isCompositeTransition(b))return;
 ctx.save();ctx.setTransform(1,0,0,1,0,0);ctx.globalCompositeOperation='source-over';ctx.globalAlpha=b.alpha;
 if('filter' in ctx)ctx.filter='none';
 ctx.fillStyle=b.color;ctx.fillRect(0,0,canvas.width,canvas.height);ctx.restore();
}
// True adjacent-frame composition. Each source is a complete, opaque native
// composition (including authored titles/layers). Integer pixel boundaries
// avoid gaps and interpolation seams; current source timing is not changed.
export function drawCompositeTransition(ctx,canvas,b,outgoing,incoming){
 if(!isCompositeTransition(b))return;
 const w=canvas.width,h=canvas.height,q=Math.max(0,Math.min(1,b.phase));
 ctx.save();ctx.setTransform(1,0,0,1,0,0);ctx.globalCompositeOperation='source-over';ctx.globalAlpha=1;if('filter' in ctx)ctx.filter='none';
 if(b.kind==='push_up'){
  const dy=Math.round(h*q);ctx.drawImage(outgoing,0,-dy,w,h);ctx.drawImage(incoming,0,h-dy,w,h);
 }else if(b.kind==='wipe_left'){
  const dx=Math.round(w*q);ctx.drawImage(outgoing,0,0,w,h);
  if(dx>0)ctx.drawImage(incoming,w-dx,0,dx,h,w-dx,0,dx,h);
 }else{
  const dx=Math.round(w*q),left=Math.floor((w-dx)/2);ctx.drawImage(outgoing,0,0,w,h);
  if(dx>0)ctx.drawImage(incoming,left,0,dx,h,left,0,dx,h);
 }
 ctx.restore();
}
export function opposingBoundaryFrame(b){return b.frame<b.cut?b.cut:b.cut-1}
const $=id=>document.getElementById(id);
export function installTransitionInspector(){
 const panel=document.createElement('details');panel.id='sceneTransition';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Scene transition';panel.append(summary);
 const kind=document.createElement('select');kind.id='transitionKind';for(const [value,label] of Object.entries(modes))kind.add(new Option(label,value));
 const count=document.createElement('input');Object.assign(count,{id:'transitionFrames',type:'number',min:1,max:60,step:1,value:12});
 const label=(name,field)=>{const l=document.createElement('label');l.append(name,field);panel.append(l)};
 label('Entrance at cut',kind);label('Frames each side',count);
 const hint=document.createElement('small');hint.id='transitionHint';hint.className='effect-help';panel.append(hint);
 $('clipColor').parentElement.before(panel);
 kind.onchange=()=>{count.disabled=kind.value==='cut';hint.textContent='Apply to save. Transition covers both sides only when scenes touch.'};
 count.oninput=()=>{hint.textContent='Apply to save. Short scenes limit the effective span.'};
}
export function syncTransitionInspector(c,locked,project){
 const panel=$('sceneTransition'),kind=$('transitionKind'),count=$('transitionFrames'),t=transitionOf(c);
 panel.hidden=c?.track!=='Scenes';kind.value=t.kind;count.value=t.frames||12;
 kind.disabled=locked;count.disabled=locked||t.kind==='cut';
 const b=sceneBoundary(project,c);
 $('transitionHint').textContent=t.kind==='cut'?'Hard cut; choose a dip, wipe, push or split reveal.':b?`${2*b.half} frames total · ${(2*b.half/project.fps).toFixed(2)}s · centered at the scene cut${isCompositeTransition(b)?' · opposite boundary frame held':''}`:'Saved; inactive until an unambiguous adjacent scene touches this cut.';
}
export function readSceneTransition(){
 const kind=$('transitionKind').value;
 if(kind==='cut')return {kind,frames:0};
 const frames=Number($('transitionFrames').value);
 if(!Object.hasOwn(modes,kind)||!Number.isInteger(frames)||frames<1||frames>60)throw Error('Transition requires 1–60 whole frames per side');
 return {kind,frames};
}
