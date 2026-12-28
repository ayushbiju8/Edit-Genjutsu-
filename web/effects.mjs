// Local compositor tools shared by preview and exported frame rendering.
import {motion,LINEAR,clamp,frameContains,localFrame,sampleProperty,CROP_PROPERTIES,isCropProperty,baseValue} from "./motion.mjs";
import {mediaGeometry} from './presentation.mjs';
export const DEFAULT_EFFECTS=Object.freeze({
  layer:0,fit:'cover',frame:true,brightness:1,contrast:1,saturation:1,blur:0,ambient:false
});
export const effectsOf=c=>({...DEFAULT_EFFECTS,...c?.effects});
export function mediaLayers(clips,t){
 return clips.map((clip,index)=>({clip,index}))
  .filter(({clip:c})=>c.track==='Media'&&frameContains(c,t))
  .sort((a,b)=>effectsOf(a.clip).layer-effectsOf(b.clip).layer||a.index-b.index)
  .map(({clip})=>clip);
}
export function fitRect(w,h,fit,width=746,height=600){
 if(!Number.isFinite(w)||!Number.isFinite(h)||w<=0||h<=0)throw Error('Invalid media dimensions');
 const k=(fit==='contain'?Math.min:Math.max)(width/w,height/h);
 return [-w*k/2,-h*k/2,w*k,h*k];
}
// Canvas filter lengths live in destination pixels, not logical composition pixels.
// Focus moves the covered pixels inside the fixed aperture. Never move
// the entire layer or expose empty borders when the center is near an edge.
export function focusedFitRect(w,h,fit,width,height,focusX,focusY,cropZoom){
 const r=fitRect(w,h,fit,width,height);
 if(fit!=='cover')return r;
 const z=clamp(Number.isFinite(cropZoom)?cropZoom:1,1,1.18);
 if(z===1&&focusX==null&&focusY==null)return r;
 const x=clamp(Number.isFinite(focusX)?focusX:0.5,0,1),y=clamp(Number.isFinite(focusY)?focusY:0.5,0,1);
 const sw=r[2]*z,sh=r[3]*z;
 return [-width/2-clamp(sw*x-width/2,0,Math.max(0,sw-width)),
         -height/2-clamp(sh*y-height/2,0,Math.max(0,sh-height)),sw,sh];
}
// Typed foreground plate owns its own same-frame matte; legacy contain
// geometry and ambient behavior remain unchanged.
export function foregroundAperture(e,w,h){
 if(e.foreground_panel==null)return [w,h];
 if(![w,h].every(Number.isFinite)||w<=0||h<=0||Math.abs(w/h-9/16)>1e-6||e.fit!=='cover'||e.ambient||e.inset||e.frame||(e.crop_zoom!=null&&e.crop_zoom!==1)||!['four_five','square'].includes(e.foreground_panel))throw Error('Invalid portrait foreground panel');
 return [w,e.foreground_panel==='four_five'?w*5/4:w];
}
// The context/detail treatment is a pure function of the currently loaded
// original frame and clip-local time. It never loads another image, seeks,
// stretches, tracks an object, or supplies an image from a different time.
export function contextDetailGeometry(w,h,clip,t,fps,width,height){
 const e=effectsOf(clip),d=e.context_detail;
 if(d==null)return null;
 const finite=[w,h,width,height,t,clip.start,clip.duration,clip.source_in??0,d.source_aspect,d.focus_x].every(Number.isFinite);
 const aligned=n=>Math.abs(n*fps-Math.round(n*fps))<=1e-6;
 const actual=w/h,frames=Math.round(clip.duration*fps);
 const blockedKey=(clip.keyframes||[]).some(k=>k.property!=='opacity');
 if(!finite||![24,25,30,60].includes(fps)||w<=0||h<=0||width<=0||height<=0||Math.abs(width/height-9/16)>1e-6||
    clip.track!=='Media'||!clip.asset_id||clip.motion!=='none'||(clip.x??0)!==0||(clip.y??0)!==0||(clip.scale??1)!==1||(clip.rotation??0)!==0||blockedKey||
    e.fit!=='contain'||!e.ambient||e.frame||e.inset!=null||e.active_picture!=null||e.foreground_panel!=null||e.blur!==0||
    e.crop_focus_x!=null||e.crop_focus_y!=null||e.crop_zoom!=null||
    !aligned(clip.start)||!aligned(clip.duration)||!aligned(clip.source_in??0)||
    !Number.isSafeInteger(d.anchor_offset_frames)||!Number.isSafeInteger(d.anchor_frames)||d.anchor_offset_frames<fps*3||
    d.anchor_frames<Math.ceil(1.5*fps)||d.anchor_frames>6*fps||d.anchor_offset_frames+d.anchor_frames!==frames||
    d.source_aspect<1.5||d.source_aspect>2.4||Math.abs(actual/d.source_aspect-1)>0.01||d.focus_x<0||d.focus_x>1)
  throw Error('Invalid context/detail original video geometry');
 const full=fitRect(w,h,'contain',width,height);
 const elapsed=localFrame(clip,t,fps)-d.anchor_offset_frames;
 // No change whatsoever before anchor (including backward seeks).
 if(elapsed<=0||elapsed>=d.anchor_frames)return {context:full,detail:null,source:null,detailAlpha:0};
 const panelW=.93*width,contextH=panelW/actual,gutter=.03*height,stackH=panelW+gutter+contextH;
 if(stackH>height+1e-6)throw Error('Context/detail panels exceed portrait aperture');
 const top=-stackH/2;
 const lower=[-panelW/2,top+panelW+gutter,panelW,contextH];
 const square=[-panelW/2,top,panelW,panelW];
 const smooth=x=>{const u=clamp(x,0,1);return u*u*(3-2*u)};
 const shift=smooth(elapsed/6),context=full.map((v,i)=>v+(lower[i]-v)*shift);
 const detailAlpha=smooth((elapsed-6)/6);
 if(detailAlpha<=0)return {context,detail:null,source:null,detailAlpha:0};
 // The detail uses the full raw source height and a square horizontal
 // window clamped inside the same original frame. The context stays whole.
 return {context,detail:square,source:[clamp(w*d.focus_x-h/2,0,w-h),0,h,h],detailAlpha};
}
export function cropRectAtTime(w,h,clip,t,fps,width,height){
 const e=effectsOf(clip),active=e.active_picture;
 [width,height]=foregroundAperture(e,width,height);
 if(e.foreground_panel&&(clip.keyframes||[]).some(k=>k.property==="crop_zoom"))throw Error("Foreground panel cannot use crop magnification keys");
 const animated=e.fit==='cover'&&!e.inset&&(clip.keyframes||[]).some(k=>isCropProperty(k.property));
 const f=localFrame(clip,t,fps);
 const [x,y,z]=animated?CROP_PROPERTIES.map(prop=>sampleProperty(clip,prop,f)):[e.crop_focus_x,e.crop_focus_y,e.crop_zoom];
 if(active){
  const src=activePictureSourceRect(w,h,active);
  // All editable focus coordinates remain relative to the ORIGINAL source.
  // Convert vertical focus into the measured active aperture only here.
  const localY=clamp(((y??.5)-active.top)/(active.bottom-active.top),0,1);
  return focusedFitRect(src[2],src[3],'cover',width,height,x,localY,1);
 }
 return focusedFitRect(w,h,e.fit,width,height,x,y,z);
}
export function reconcileCropKeyframes(previous,next,asset){
 const valid=previous.effects?.foreground_panel===next.effects?.foreground_panel&&next.track==='Media'&&next.effects?.fit==='cover'&&!next.effects?.inset&&asset?.id===next.asset_id&&['image','video'].includes(asset?.kind)&&!asset.efhub_capture;
 const original=previous.keyframes||[];
 const sourceChanged=next.asset_id!==previous.asset_id||next.source_in!==previous.source_in;
 return original.filter(k=>!isCropProperty(k.property)||(valid&&!sourceChanged&&(!(next.effects?.active_picture||next.effects?.foreground_panel)||k.property!=='crop_zoom')&&baseValue(previous,k.property)===baseValue(next,k.property)));
}
export function clearStaleContextDetail(previous,next,asset){
 if(!next.effects?.context_detail)return next;
 const stale=previous.asset_id!==next.asset_id||previous.source_in!==next.source_in||previous.duration!==next.duration||
    asset?.id!==next.asset_id||asset?.kind!=='video'||asset.efhub_capture||next.track!=='Media'||next.motion!=='none'||
    (next.x??0)!==0||(next.y??0)!==0||(next.scale??1)!==1||(next.rotation??0)!==0||
    (next.keyframes||[]).some(k=>k.property!=='opacity');
 if(!stale)return next;
 const effects={...next.effects};delete effects.context_detail;
 return {...next,effects};
}
export function filterString(e,canvasWidth=1080,logicalWidth=1080){
 const filters=[];
 if(e.brightness!==1)filters.push(`brightness(${e.brightness})`);
 if(e.contrast!==1)filters.push(`contrast(${e.contrast})`);
 if(e.saturation!==1)filters.push(`saturate(${e.saturation})`);
 if(e.blur>0)filters.push(`blur(${e.blur*canvasWidth/logicalWidth}px)`);
 return filters.join(' ')||'none';
}
// Each immutable decoded still owns at most one 96-pixel-long cached matte.
// Replacing/releasing the image releases the cache. Still blur is paid once.
// Videos use a separate bounded pair of tiny surfaces, refreshed synchronously.
const ambientCache=new WeakMap();
function ambientMatte(image,width,height){
 const scale=96/Math.max(width,height),w=Math.max(1,Math.round(width*scale)),h=Math.max(1,Math.round(height*scale));
 const prior=ambientCache.get(image);
 if(prior?.width===w&&prior.height===h)return prior;
 const canvas=document.createElement('canvas');canvas.width=w;canvas.height=h;
 const ctx=canvas.getContext('2d',{alpha:false});
 ctx.fillStyle='#151820';ctx.fillRect(0,0,w,h);
 // Overscan the low-resolution draw so the blur never exposes a black seam.
 const z=1.45,sw=image.naturalWidth,sh=image.naturalHeight;
 ctx.save();
 ctx.translate(w/2,h/2);
 if('filter' in ctx)ctx.filter='blur(7px) brightness(0.50) saturate(0.65)';
 ctx.drawImage(image,...fitRect(sw,sh,'cover',w*z,h*z));
 ctx.restore();
 ctx.fillStyle='rgba(14,17,24,0.23)';ctx.fillRect(0,0,w,h);
 ambientCache.set(image,canvas);return canvas;
}
const videoMatteCache=new WeakMap();
function videoAmbientMatte(video,width,height,sourceRect=null){
 const scale=96/Math.max(width,height),w=Math.max(1,Math.round(width*scale)),h=Math.max(1,Math.round(height*scale));
 let entry=videoMatteCache.get(video);
 if(!entry||entry.matte.width!==w||entry.matte.height!==h){
  const scratch=document.createElement('canvas'),matte=document.createElement('canvas');
  scratch.width=matte.width=w;scratch.height=matte.height=h;
  entry={scratch,matte,sourceCtx:scratch.getContext('2d',{alpha:false}),matteCtx:matte.getContext('2d',{alpha:false})};
  videoMatteCache.set(video,entry);
 }
 const {scratch,matte,sourceCtx,matteCtx}=entry;
 // The source is the very same paused/seeked element used for the sharp draw.
 // Never seek, prefetch, or cache a video image by timestamp. Every render
 // samples its actual currently presented frame and then paints synchronously.
 // The blur input and destination are tiny even when the original is 4K.
 sourceCtx.fillStyle='#151820';sourceCtx.fillRect(0,0,w,h);
 sourceCtx.save();
 try{
  sourceCtx.translate(w/2,h/2);sourceCtx.imageSmoothingEnabled=true;sourceCtx.imageSmoothingQuality='high';
  if(sourceRect)sourceCtx.drawImage(video,...sourceRect,...fitRect(sourceRect[2],sourceRect[3],'cover',w,h));
  else sourceCtx.drawImage(video,...fitRect(video.videoWidth||video.naturalWidth,video.videoHeight||video.naturalHeight,'cover',w,h));
 }finally{sourceCtx.restore()}
 matteCtx.fillStyle='#151820';matteCtx.fillRect(0,0,w,h);
 matteCtx.save();
 try{
  matteCtx.translate(w/2,h/2);
  if('filter' in matteCtx)matteCtx.filter='blur(7px) brightness(0.50) saturate(0.65)';
  const z=1.45;matteCtx.drawImage(scratch,-w*z/2,-h*z/2,w*z,h*z);
 }finally{matteCtx.restore()}
 matteCtx.fillStyle='rgba(14,17,24,0.23)';matteCtx.fillRect(0,0,w,h);
 return matte;
}
function drawAmbientOutsideRects(ctx,image,g,rects,sourceRect=null){
 // Draw only the uncovered area, never an underlay beneath the foreground.
 // This preserves exact sharp pixels, including transparency and opacity fades
 // when a second media layer overlaps; it is a matte, not another media clip.
 if(rects.length===1&&rects[0][2]>=g.width-.01&&rects[0][3]>=g.height-.01)return;
 ctx.save();
 try{
  ctx.beginPath();ctx.rect(-g.width/2,-g.height/2,g.width,g.height);
  for(const rect of rects)ctx.rect(...rect);ctx.clip('evenodd');
  ctx.imageSmoothingEnabled=true;ctx.imageSmoothingQuality='high';
  const matte=(image.videoWidth||image.nativeOriginalVideo)?videoAmbientMatte(image,g.width,g.height,sourceRect):ambientMatte(image,g.width,g.height);
  ctx.drawImage(matte,-g.width/2,-g.height/2,g.width,g.height);
 }finally{ctx.restore()}
}
function drawAmbientBars(ctx,image,g,foreground,sourceRect=null){
 drawAmbientOutsideRects(ctx,image,g,[foreground],sourceRect);
}
export function activePictureSourceRect(w,h,picture){
 if(!picture||![w,h,picture.top,picture.bottom].every(Number.isFinite)||w<=0||h<=0||picture.top<0.03125||picture.top>0.203125||picture.bottom<0.796875||picture.bottom>0.96875||Math.abs(picture.top-(1-picture.bottom))>0.016)throw Error('Invalid sampled active picture');
 return [0,h*picture.top,w,h*(picture.bottom-picture.top)];
}
export function drawSource(ctx,loaded,clip,t,fps,spec,accent,canvasWidth){
 const m=motion(clip,t,fps),e=effectsOf(clip),g=mediaGeometry(spec,clip);
 if(e.foreground_panel!=null&&(!spec.fullBleed||g.frame||g.scale!==1||g.tilt!==0||m.x!==0||m.y!==0||m.s!==1||m.rotation!==0))throw Error('Foreground panel requires portrait full bleed');
 if(e.context_detail!=null&&(!spec.fullBleed||g.frame||g.scale!==1||g.tilt!==0||m.x!==0||m.y!==0||m.s!==1||m.rotation!==0||!(loaded.nativeOriginalVideo||(loaded.videoWidth&&loaded.readyState>=2))))
  throw Error('Context/detail requires an available original video frame in portrait full bleed');
 ctx.save();
 try{
  ctx.translate(g.x+m.x,g.y+m.y);
  ctx.scale(m.s*g.scale,m.s*g.scale);
  ctx.globalAlpha=m.alpha;
  ctx.rotate(g.tilt+m.rotation);
  if(e.frame&&g.frame){
   // Only the frame, not an opaque backing under the image. This preserves
   // alpha blending when a partially transparent media layer overlaps another.
   ctx.fillStyle=clip.color||accent;
   ctx.beginPath();ctx.rect(-402,-332,804,664);ctx.rect(-373,-300,746,600);ctx.fill('evenodd');
  }
  const w=loaded.videoWidth||loaded.naturalWidth,h=loaded.videoHeight||loaded.naturalHeight;
  if(!w||!h){if(e.context_detail!=null)throw Error('Context/detail original video frame dimensions unavailable');return;}
  ctx.beginPath();ctx.rect(-g.width/2,-g.height/2,g.width,g.height);ctx.clip();
  const active=e.active_picture;
  const sourceRect=active?activePictureSourceRect(w,h,active):null;
  const foreground=cropRectAtTime(w,h,clip,t,fps,g.width,g.height);
  const contextDetail=contextDetailGeometry(w,h,clip,t,fps,g.width,g.height);
  if(contextDetail){
   const {context,detail,source,detailAlpha}=contextDetail;
   // The current full-source panel and optional same-frame square detail
   // are disjoint. Exclude both from the backdrop; never double-composite
   // the clip opacity beneath either sharply sampled panel.
   drawAmbientOutsideRects(ctx,loaded,g,detail?[context,detail]:[context]);
   const filter=filterString(e,canvasWidth,spec.canvasW||1080);
   if(filter!=='none'){
    if(!('filter' in ctx))throw Error('This browser does not support Canvas media filters');
    ctx.filter=filter;
   }
   ctx.drawImage(loaded,...context);
   if(detail){
    ctx.save();
    try{ctx.globalAlpha=m.alpha*detailAlpha;ctx.drawImage(loaded,...source,...detail)}
    finally{ctx.restore()}
   }
   return;
  }
  if(e.foreground_panel!=null){
   const [pw,ph]=foregroundAperture(e,g.width,g.height),rect=[-pw/2,-ph/2,pw,ph];
   if(!(loaded.nativeOriginalVideo||(loaded.videoWidth&&loaded.readyState>=2)))throw Error('Foreground panel original video frame unavailable');
   drawAmbientBars(ctx,loaded,g,rect,sourceRect);
   ctx.beginPath();ctx.rect(...rect);ctx.clip();
  }else if(e.ambient&&e.fit==='contain'&&spec.fullBleed&&!e.inset&&(loaded.naturalWidth||(loaded.videoWidth&&loaded.readyState>=2)))
   drawAmbientBars(ctx,loaded,g,foreground);
  const filter=filterString(e,canvasWidth,spec.canvasW||1080);
  if(filter!=='none'){
   if(!('filter' in ctx))throw Error('This browser does not support Canvas media filters');
   ctx.filter=filter;
  }
  if(sourceRect)ctx.drawImage(loaded,...sourceRect,...foreground);
  else ctx.drawImage(loaded,...foreground);
 }finally{ctx.restore()}
}
export function fadeKeys(clip,kind,frames,fps){
 // Use real editable opacity keyframes. Preserve all other animated properties.
 // Fade-out lands on the last *visible* frame, not the exclusive clip endpoint.
 const last=Math.ceil(clip.duration*fps-1e-6)-1;
 if(last<1||!['in','out','both'].includes(kind)||!Number.isInteger(frames)||frames<1||frames>90)
  throw Error('Choose a valid fade and a clip of at least two frames');
 const n=Math.min(frames,kind==='both'?Math.floor(last/2):last);
 if(kind==='both'&&n<1)throw Error('In/out requires at least three frames');
 const value=clamp(clip.opacity??1,0,1), points=new Map();
 if(kind==='in'||kind==='both'){points.set(0,0);points.set(n,value)}
 if(kind==='out'||kind==='both'){if(kind==='out')points.set(0,value);points.set(last-n,value);points.set(last,0)}
 return [...(clip.keyframes||[]).filter(k=>k.property!=='opacity'),
  ...[...points].sort((a,b)=>a[0]-b[0]).map(([frame,value])=>({property:'opacity',frame,value,curve:[...LINEAR]}))];
}
// Inspector mounts once. Some older persisted clips lack an effects object.
const controlSpecs=[
 ['effectLayer','Layer order','number',-8,8,1],
 ['effectBrightness','Brightness','number',0,2,.05],
 ['effectContrast','Contrast','number',0,2,.05],
 ['effectSaturation','Saturation','number',0,2,.05],
 ['effectBlur','Blur (px)','number',0,20,1]
];
const $=id=>document.getElementById(id);
function labeled(parent,name,el){
 const label=document.createElement('label');label.append(document.createTextNode(name+' '),el);parent.append(label);return el;
}
export function installMediaEffectsInspector(onFade,onSelect){
 const keyPicker=$('kfProperty'); if(keyPicker)for(const [prop,label]of [['crop_focus_x','Crop focus X'],['crop_focus_y','Crop focus Y'],['crop_zoom','Crop magnification']]){if(![...keyPicker.options].some(o=>o.value===prop)){const opt=new Option(label,prop);opt.disabled=true;keyPicker.append(opt);}}
 const panel=document.createElement('details');panel.id='mediaEffects';panel.hidden=true;
 const title=document.createElement('summary');title.textContent='Media effects & layer';panel.append(title);
 const layerClip=document.createElement('select');layerClip.id='effectLayerClip';layerClip.onchange=()=>onSelect(layerClip.value);labeled(panel,'Layer clip',layerClip);
 for(const [id,name,type,min,max,step]of controlSpecs){
  const el=document.createElement('input');Object.assign(el,{id,type,min,max,step});labeled(panel,name,el);
 }
 const fit=document.createElement('select');fit.id='effectFit';for(const [v,name]of [['cover','Cover / crop'],['contain','Contain / full source']]){const o=new Option(name,v);fit.append(o)}labeled(panel,'Source fit',fit);
 for(const [id,name]of [['effectFocusX','Crop focus horizontal'],['effectFocusY','Crop focus vertical']]){
  const el=document.createElement('input');Object.assign(el,{id,type:'number',min:0,max:1,step:.01,value:.5});labeled(panel,name,el);
 }
 const zoom=document.createElement('input');Object.assign(zoom,{id:'effectCropZoom',type:'number',min:1,max:1.18,step:.01,value:1});labeled(panel,'Crop magnification',zoom);
 const barCleanup=document.createElement('input');Object.assign(barCleanup,{id:'effectActivePicture',type:'checkbox'});labeled(panel,'Keep measured black-bar cleanup',barCleanup);
 zoom.title='Magnify covered source inside the fixed aperture. No effect on contained or full-source inset media.';
 const panelBox=document.createElement('input');Object.assign(panelBox,{id:'effectForegroundPanel',type:'checkbox'});labeled(panel,'Keep foreground panel',panelBox);
 const detailBox=document.createElement('input');Object.assign(detailBox,{id:'effectContextDetail',type:'checkbox'});labeled(panel,'Keep original context/detail treatment',detailBox);
 detailBox.title='Full original remains visible alongside a same-frame detail during the final anchor. Uncheck to return to ordinary contain.';
 panelBox.addEventListener('change',()=>{if(!panelBox.checked){fit.value='contain';$('effectAmbient').checked=true;$('effectAmbient').disabled=false;$('effectFocusX').value=.5;$('effectFocusY').value=.5;zoom.value=1;zoom.disabled=true;barCleanup.checked=false;}});
 const frame=document.createElement('input');frame.type='checkbox';frame.id='effectFrame';labeled(panel,'Accent border',frame);
 const ambient=document.createElement('input');ambient.type='checkbox';ambient.id='effectAmbient';labeled(panel,'Soft source backdrop',ambient);
 ambient.title='Fill empty bars with a dim, softly blurred sample of the same photo or video frame (full-bleed contain only).';
 fit.addEventListener('change',()=>{if(fit.value==='contain'&&panelBox.checked){panelBox.checked=false;$('effectFocusX').value=.5;$('effectFocusY').value=.5;zoom.value=1;barCleanup.checked=false;}ambient.disabled=ambient.dataset.available!=='true'||fit.value!=='contain';if(fit.value!=='contain')ambient.checked=false;for(const id of ['effectFocusX','effectFocusY'])$(id).disabled=fit.value!=='cover'||ambient.dataset.available!=='true';barCleanup.disabled=barCleanup.parentElement.hidden||fit.value!=='cover'||ambient.dataset.available!=='true';syncZoomAvailability();});
 const syncZoomAvailability=()=>{zoom.disabled=fit.value!=='cover'||ambient.dataset.available!=='true'||barCleanup.checked||panelBox.checked;};
 barCleanup.addEventListener('change',()=>{if(barCleanup.checked)zoom.value=1;syncZoomAvailability()});
 const help=document.createElement('small');help.textContent='Higher layers draw above lower ones. Fit and colour affect media; accent border is legacy/framed only.';help.className='effect-help';help.id='effectHelp';panel.append(help);
 const fade=document.createElement('details');fade.id='fadeEffects';fade.hidden=true;const ftitle=document.createElement('summary');ftitle.textContent='Opacity fade preset';fade.append(ftitle);
 const mode=document.createElement('select');mode.id='effectFade';for(const [v,name]of [['in','Fade in'],['out','Fade out'],['both','Fade in + out']])mode.append(new Option(name,v));labeled(fade,'Preset',mode);
 const frames=document.createElement('input');Object.assign(frames,{id:'effectFadeFrames',type:'number',min:1,max:90,step:1,value:12});labeled(fade,'Fade frames',frames);
 const apply=document.createElement('button');apply.type='button';apply.id='effectFadeApply';apply.textContent='Replace opacity keys';apply.onclick=()=>onFade(mode.value,Number(frames.value));fade.append(apply);
 const tip=document.createElement('small');tip.className='effect-help';tip.textContent='Replaces opacity keys only. Edit their frame timing in Motion curves.';fade.append(tip);
 const anchor=$('clipColor').parentElement;anchor.before(panel,fade);
}
export function syncMediaEffectsInspector(c,locked,project){
 const panel=$('mediaEffects'),fade=$('fadeEffects'),media=c?.track==='Media',visual=['Scenes','Media','Graphics','Captions'].includes(c?.track);
 panel.hidden=!media;fade.hidden=!visual;
 const picker=$('effectLayerClip');picker.replaceChildren();picker.disabled=locked||!media;
 if(media&&project){
  for(const clip of project.clips.filter(x=>x.track==='Media').sort((a,b)=>a.start-b.start||effectsOf(a).layer-effectsOf(b).layer)){
   const asset=project.assets.find(a=>a.id===clip.asset_id);
   const label=asset?.name||clip.text||clip.style||'Graphic';
   picker.append(new Option(`${label} · L${effectsOf(clip).layer} · ${clip.start.toFixed(2)}s`,clip.id));
  }
  picker.value=c.id;
 }
 const e=effectsOf(c),inset=!!e.inset;$('effectHelp').textContent=inset?'Full-source inset preserves the complete user-provided screenshot/video. Fit and color filters are locked; native position/scale keys remain editable.':'Higher layers draw above lower ones. Fit and colour affect media; accent border is legacy/framed only.';
 const fields=[['effectLayer','layer'],['effectBrightness','brightness'],['effectContrast','contrast'],['effectSaturation','saturation'],['effectBlur','blur'],['effectFit','fit']];
 for(const [id,key]of fields){$(id).value=e[key];$(id).disabled=locked||!media||(key!=='layer'&&!c?.asset_id)||(inset&&key!=='layer')}
 const ambient=$('effectAmbient'),asset=media?project?.assets.find(a=>a.id===c.asset_id):null,source=!!asset&&['image','video'].includes(asset.kind)&&!inset&&!asset.efhub_capture;
 const keyPicker=$('kfProperty'); if(keyPicker){const cropAvailable=source&&e.fit==='cover';for(const opt of keyPicker.options)if(isCropProperty(opt.value))opt.disabled=!cropAvailable||(!!(e.active_picture||e.foreground_panel)&&opt.value==='crop_zoom');if(isCropProperty(keyPicker.value)&&(!cropAvailable||((e.active_picture||e.foreground_panel)&&keyPicker.value==='crop_zoom')))keyPicker.value='x';}
 ambient.parentElement.hidden=!source;
 ambient.dataset.available=String(source&&!locked);
 ambient.checked=!!e.ambient&&e.fit==='contain';ambient.disabled=!source||locked||e.fit!=='contain';
 for(const [id,key]of [['effectFocusX','crop_focus_x'],['effectFocusY','crop_focus_y']]){$(id).value=e[key]??.5;$(id).disabled=locked||!source||inset||e.fit!=='cover';}
 $('effectCropZoom').value=e.crop_zoom??1;$('effectCropZoom').disabled=locked||!source||inset||e.fit!=='cover'||!!e.active_picture;
 const detailBox=$('effectContextDetail');detailBox.checked=!!e.context_detail;detailBox.disabled=locked||!source||!e.context_detail;detailBox.parentElement.hidden=!e.context_detail;
 const panelBox=$('effectForegroundPanel');panelBox.checked=!!e.foreground_panel;panelBox.disabled=locked||!source||!e.foreground_panel;panelBox.parentElement.hidden=!e.foreground_panel;
 if(e.foreground_panel){ambient.checked=false;ambient.disabled=true;$('effectCropZoom').disabled=true;}
 const activePicture=$('effectActivePicture');activePicture.checked=!!e.active_picture;activePicture.disabled=locked||!source||!e.active_picture||e.fit!=='cover';activePicture.parentElement.hidden=!e.active_picture;
 $('effectFrame').checked=e.frame;$('effectFrame').disabled=locked||!media||!c?.asset_id||inset||!!e.foreground_panel;
 for(const id of ['effectFade','effectFadeFrames','effectFadeApply'])$(id).disabled=locked||!visual;
}
export function readMediaEffects(c){
 const e=effectsOf(c);
 const number=(id,min,max)=>{
  const el=$(id),v=Number(el.value);
  if(el.value===''||!Number.isFinite(v)||v<min||v>max)throw Error('Invalid effect value: '+id);
  return v;
 };
 e.layer=number('effectLayer',-8,8);
 if(!Number.isInteger(e.layer))throw Error('Layer order must be an integer');
 if(c.asset_id){
  e.fit=$('effectFit').value;e.frame=$('effectFrame').checked;
  e.ambient=$('effectAmbient').dataset.available==='true'&&e.fit==='contain'&&$('effectAmbient').checked;
  if(e.foreground_panel){if(!$('effectForegroundPanel')?.checked||e.fit!=='cover'){delete e.foreground_panel;delete e.crop_focus_x;delete e.crop_focus_y;delete e.crop_zoom;if(e.fit==='contain')delete e.active_picture;}else{e.ambient=false;e.frame=false;delete e.crop_zoom;}}
  e.brightness=number('effectBrightness',0,2);e.contrast=number('effectContrast',0,2);
  e.saturation=number('effectSaturation',0,2);e.blur=number('effectBlur',0,20);
  if(e.fit==='cover'){
   const x=number('effectFocusX',0,1),y=number('effectFocusY',0,1);
   const z=number('effectCropZoom',1,1.18);
   if(e.active_picture&&(z!==1||!$('effectActivePicture')?.checked))delete e.active_picture;
   if(x===.5)delete e.crop_focus_x;else e.crop_focus_x=x;
   if(y===.5)delete e.crop_focus_y;else e.crop_focus_y=y;
   if(z===1)delete e.crop_zoom;else e.crop_zoom=z;
  }else{delete e.crop_focus_x;delete e.crop_focus_y;delete e.crop_zoom;delete e.active_picture;}
  if(e.context_detail&&(!$('effectContextDetail')?.checked||e.fit!=='contain'||!e.ambient||e.frame||e.blur!==0||e.inset||e.active_picture||e.foreground_panel||e.crop_focus_x!=null||e.crop_focus_y!=null||e.crop_zoom!=null))delete e.context_detail;
 }
 return e;
}
