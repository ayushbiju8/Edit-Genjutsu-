import {test} from 'node:test';
import assert from 'node:assert/strict';
import {DEFAULT_EFFECTS,effectsOf,mediaLayers,fitRect,focusedFitRect,activePictureSourceRect,filterString,fadeKeys} from '../web/effects.mjs';
import {sampleProperty} from '../web/motion.mjs';
test('default, cover/contain rectangles and scaled blur',()=>{
 assert.deepEqual(effectsOf({}),DEFAULT_EFFECTS);
 assert.deepEqual(fitRect(1000,500,'contain',800,600),[-400,-200,800,400]);
 assert.deepEqual(fitRect(1000,500,'cover',800,600),[-600,-300,1200,600]);
 assert.throws(()=>fitRect(0,2,'cover'));
 assert.equal(filterString(DEFAULT_EFFECTS),'none');
 assert.equal(filterString(effectsOf({effects:{brightness:.8,saturation:0,blur:10}}),540),'brightness(0.8) saturate(0) blur(5px)');
});
test('focused cover crops move source within fixed aperture, no exposed borders',()=>{
 assert.deepEqual(focusedFitRect(1000,500,'cover',800,600),fitRect(1000,500,'cover',800,600));
 assert.deepEqual(focusedFitRect(1000,500,'cover',800,600,0.2,0.5),[-400,-300,1200,600]);
 assert.deepEqual(focusedFitRect(1000,500,'cover',800,600,1,0.5),[-800,-300,1200,600]);
 assert.deepEqual(focusedFitRect(1000,500,'contain',800,600,0.2,0.5),[-400,-200,800,400]);
 assert.deepEqual(focusedFitRect(500,1000,'cover',800,600,0.5,0),[-400,-300,800,1600]);
});
test('bounded cover zoom magnifies inside the aperture and enables focus on both axes',()=>{
 const args=[1000,500,'cover',800,600];
 assert.deepEqual(focusedFitRect(...args,undefined,undefined,1),fitRect(...args));
 assert.deepEqual(focusedFitRect(...args,.2,.5,1),focusedFitRect(...args,.2,.5));
 assert.deepEqual(focusedFitRect(1000,500,'contain',800,600,0,1,1.18),[-400,-200,800,400]);
 const equal=(a,b)=>assert.ok(Math.abs(a-b)<1e-8,`${a} != ${b}`);
 for(const [sw,sh] of [[1920,1012],[500,1000],[600,600]]){
  for(const x of [0,.21,.5,.78,1])for(const y of [0,.21,.5,.78,1]){
   const [left,top,w,h]=focusedFitRect(sw,sh,'cover',720,1280,x,y,1.18);
   assert.ok(left<=-360+1e-8&&top<=-640+1e-8&&left+w>=360-1e-8&&top+h>=640-1e-8);
   equal(w/h,sw/sh);
  }
 }
 const centered=focusedFitRect(...args,.5,.5,1.12),bottom=focusedFitRect(...args,.5,1,1.12),top=focusedFitRect(...args,.5,0,1.12);
 equal(centered[3],672);equal(bottom[1],-372);equal(top[1],-300);
 assert.deepEqual(focusedFitRect(...args,undefined,undefined,999),focusedFitRect(...args,undefined,undefined,1.18));
 assert.deepEqual(focusedFitRect(...args,undefined,undefined,NaN),fitRect(...args));
 assert.deepEqual(focusedFitRect(...args,undefined,undefined,0.5),fitRect(...args));
});
test('media layers preserve project order on ties, exclude inactive and audio',()=>{
 const clips=[
 {id:'A',track:'Media',start:0,duration:2,effects:{layer:1}},
 {id:'B',track:'Media',start:0,duration:2,effects:{layer:-1}},
 {id:'C',track:'Media',start:0,duration:2,effects:{layer:1}},
 {id:'D',track:'Media',start:2,duration:2},
 {id:'E',track:'Music',start:0,duration:4}];
 assert.deepEqual(mediaLayers(clips,1).map(c=>c.id),['B','A','C']);
 assert.deepEqual(mediaLayers(clips,2).map(c=>c.id),['D']);
});
test('fade presets author real keys at exact visible frames, retain other animation',()=>{
 const clip={duration:2,opacity:.8,keyframes:[{property:'x',frame:7,value:10},{property:'opacity',frame:7,value:.1}]};
 const keys=fadeKeys(clip,'both',15,30),c={...clip,keyframes:keys};
 assert.deepEqual(keys.filter(k=>k.property==='opacity').map(k=>[k.frame,k.value]),[[0,0],[15,.8],[44,.8],[59,0]]);
 assert.equal(keys[0].property,'x');
 assert.equal(sampleProperty(c,'opacity',0),0);
 assert.ok(Math.abs(sampleProperty(c,'opacity',7)-(.8*7/15))<1e-6);
 assert.equal(sampleProperty(c,'opacity',15),.8);
 assert.equal(sampleProperty(c,'opacity',59),0);
 assert.deepEqual(fadeKeys({duration:3/30},'both',90,30).map(k=>k.frame),[0,1,2]);
 assert.throws(()=>fadeKeys({duration:1/30},'out',1,30));
 assert.throws(()=>fadeKeys(clip,'in',0,30));
});

test('animated crop stays in fixed aperture and manual edits reconcile only crop keys',async()=>{
 const {cropRectAtTime,reconcileCropKeyframes}=await import('../web/effects.mjs');
 const c={track:'Media',asset_id:'a',source_in:0,start:2,duration:1,effects:{fit:'cover',crop_focus_x:.2,crop_zoom:1.04},keyframes:[
 {property:'crop_focus_x',frame:30,value:.8},{property:'crop_focus_y',frame:0,value:0},{property:'crop_focus_y',frame:30,value:1},{property:'crop_zoom',frame:30,value:1.18},{property:'x',frame:0,value:12}]};
 const a={id:'a',kind:'video'};
 for(let f=0;f<=30;f++){
  const [x,y,w,h]=cropRectAtTime(1920,1012,c,2+f/30,30,720,1280);
  assert.ok(x<=-360+1e-5&&y<=-640+1e-5&&x+w>=360-1e-5&&y+h>=640-1e-5);
  assert.ok(Math.abs(w/h-1920/1012)<1e-6);
 }
 assert.deepEqual(cropRectAtTime(1920,1012,c,2.5,30,720,1280),cropRectAtTime(1920,1012,c,2.5,30,720,1280));
 assert.equal(reconcileCropKeyframes(c,c,a).length,5);
 for(const changed of [{...c,asset_id:'b'},{...c,source_in:1},{...c,effects:{fit:'contain'}}]){
   assert.deepEqual(reconcileCropKeyframes(c,changed,a).map(k=>k.property),['x']);
 }
 assert.equal(reconcileCropKeyframes(c,{...c,effects:{...c.effects,crop_focus_x:.7}},a).filter(k=>k.property==='crop_focus_x').length,0);
 assert.deepEqual(reconcileCropKeyframes(c,c,{...a,efhub_capture:{}}).map(k=>k.property),['x']);
});

test('measured matte removes encoded horizontal bars without enlarging zoom',()=>{
 const src=activePictureSourceRect(960,720,{top:.125,bottom:.875});
 assert.deepEqual(src,[0,90,960,540]);
 const r=fitRect(src[2],src[3],'cover',720,1280);
 assert.equal(r[3],1280);assert.ok(r[2]>720);
 assert.throws(()=>activePictureSourceRect(960,720,{top:.4,bottom:.6}));
 assert.throws(()=>activePictureSourceRect(960,720,{top:.125,bottom:.96}));
});

test('measured matte uses full-source animated focus and nine-argument source draw',async()=>{
 const {cropRectAtTime,reconcileCropKeyframes,drawSource}=await import('../web/effects.mjs');
 const active={top:.125,bottom:.875},asset={id:'a',kind:'video'};
 const c={track:'Media',asset_id:'a',source_in:0,start:2,duration:1,motion:'none',effects:{fit:'cover',active_picture:active,crop_focus_x:.2,crop_focus_y:.3125},keyframes:[
 {property:'crop_focus_x',frame:30,value:.8},{property:'crop_focus_y',frame:30,value:.6875},{property:'x',frame:0,value:0}]};
 // Portrait source to landscape canvas: vertical focus must convert from full
 // source .3125/.6875 to active-aperture .25/.75 (rather than .3125/.6875).
 const y0=cropRectAtTime(360,960,c,2,30,800,450);
 const y1=cropRectAtTime(360,960,c,3,30,800,450);
 assert.deepEqual(y0,focusedFitRect(360,720,'cover',800,450,.2,.25,1));
 assert.deepEqual(y1,focusedFitRect(360,720,'cover',800,450,.8,.75,1));
 const x0=cropRectAtTime(960,720,c,2,30,720,1280),x1=cropRectAtTime(960,720,c,3,30,720,1280);
 assert.ok(x1[0]<x0[0]);assert.equal(x0[2],x1[2]);assert.equal(x0[3],1280);
 const calls=[],ctx={save(){},restore(){},translate(){},scale(){},rotate(){},beginPath(){},rect(){},clip(){},drawImage(...args){calls.push(args)}};
 const loaded={videoWidth:960,videoHeight:720},spec={fullBleed:true,canvasW:720,canvasH:1280};
 drawSource(ctx,loaded,c,2,30,spec,'#fff',720);
 assert.deepEqual(calls,[[loaded,0,90,960,540,...x0]]);
 assert.equal(reconcileCropKeyframes(c,c,asset).length,3);
 const withZoom={...c,keyframes:[...c.keyframes,{property:'crop_zoom',frame:0,value:1}]};
 assert.deepEqual(reconcileCropKeyframes(withZoom,withZoom,asset).map(k=>k.property),['crop_focus_x','crop_focus_y','x']);
 assert.deepEqual(reconcileCropKeyframes(c,{...c,effects:{...c.effects,crop_focus_x:.5}},asset).map(k=>k.property),['crop_focus_y','x']);
});

test('panel crops use exact portrait aperture and disjoint same-frame matte',async()=>{
 const {foregroundAperture,cropRectAtTime,drawSource,reconcileCropKeyframes}=await import('../web/effects.mjs');
 const e={fit:'cover',ambient:false,frame:false,foreground_panel:'four_five',active_picture:{top:.125,bottom:.875},crop_focus_x:.2,crop_focus_y:.3125};
 const c={track:'Media',asset_id:'a',source_in:0,start:0,duration:1,motion:'none',effects:e,keyframes:[{property:'crop_focus_x',frame:0,value:.2,curve:[0,0,1,1]},{property:'opacity',frame:0,value:1,curve:[0,0,1,1]}]};
 const d=cropRectAtTime(1920,1080,c,0,30,1080,1920);
 assert.deepEqual(foregroundAperture(e,720,1280),[720,900]);
 assert.deepEqual(foregroundAperture({...e,foreground_panel:'square'},720,1280),[720,720]);
 assert.deepEqual(d,focusedFitRect(1920,810,'cover',1080,1350,.2,.25,1));
 assert.deepEqual(cropRectAtTime(1920,1080,{...c,effects:{...e,foreground_panel:'square'}},0,30,1080,1920),focusedFitRect(1920,810,'cover',1080,1080,.2,.25,1));
 assert.throws(()=>cropRectAtTime(1920,1080,c,0,30,1920,1080));
 assert.throws(()=>foregroundAperture({...e,ambient:true},720,1280));
 const doc=globalThis.document,scratch=[],draws=[],rects=[],clips=[];
 const stub={save(){},restore(){},translate(){},scale(){},rotate(){},fillRect(){},drawImage(...a){scratch.push(a)}};
 globalThis.document={createElement:()=>({getContext:()=>({...stub})})};
 try{
  const ctx={...stub,beginPath(){},rect(...a){rects.push(a)},clip(rule){clips.push(rule)},drawImage(...a){draws.push(a)}};
  const loaded={videoWidth:1920,videoHeight:1080,readyState:2};
  drawSource(ctx,loaded,c,0,30,{fullBleed:true,canvasW:1080,canvasH:1920},'#fff',1080);
  assert.deepEqual(rects,[[-540,-960,1080,1920],[-540,-960,1080,1920],[-540,-675,1080,1350],[-540,-675,1080,1350]]);
  assert.deepEqual(clips,[undefined,'evenodd',undefined]);
  assert.equal(draws.length,2);assert.deepEqual(draws[0].slice(1),[-540,-960,1080,1920]);
  assert.deepEqual(draws[1],[loaded,0,135,1920,810,...d]);assert.deepEqual(scratch[0].slice(0,5),[loaded,0,135,1920,810]);
  assert.throws(()=>drawSource(ctx,loaded,c,0,30,{fullBleed:false,mediaY:960,mediaScale:1},'#fff',1080));
 } finally{globalThis.document=doc}
 const next={...c,effects:{fit:'cover',crop_focus_x:.2}};
 assert.deepEqual(reconcileCropKeyframes(c,next,{id:'a',kind:'video'}).map(k=>k.property),['opacity']);
});

const detailClip=(fps=30,sourceAspect=16/9)=>({
 track:'Media',asset_id:'video',start:1,source_in:2,duration:15,motion:'none',x:0,y:0,scale:1,rotation:0,opacity:.6,
 effects:{fit:'contain',ambient:true,frame:false,context_detail:{anchor_offset_frames:10*fps,anchor_frames:5*fps,source_aspect:sourceAspect,focus_x:.72}}
});
test('context/detail is frame-local, preserves whole context and never overlaps the upper crop',async()=>{
 const {contextDetailGeometry}=await import('../web/effects.mjs');
 for(const fps of [24,25,30,60]){
  const clip=detailClip(fps),w=1920,h=1080,W=1080,H=1920,at=f=>clip.start+f/fps;
  const full=fitRect(w,h,'contain',W,H);
  const before=contextDetailGeometry(w,h,clip,at(10*fps-1),fps,W,H);
  assert.deepEqual(before,{context:full,detail:null,source:null,detailAlpha:0});
  assert.deepEqual(contextDetailGeometry(w,h,clip,at(10*fps),fps,W,H),before);
  let previousY=full[1],lastAlpha=0;
  for(let f=1;f<5*fps;f++){
   const p=contextDetailGeometry(w,h,clip,at(10*fps+f),fps,W,H);
   assert.ok(p.context[1]>=previousY-1e-8);previousY=p.context[1];
   assert.ok(Math.abs(p.context[2]/p.context[3]-w/h)<1e-10);
   assert.ok(p.context[0]>=-W/2&&p.context[1]>=-H/2&&p.context[0]+p.context[2]<=W/2+1e-8&&p.context[1]+p.context[3]<=H/2+1e-8);
   if(f<=6){assert.equal(p.detail,null);assert.equal(p.detailAlpha,0)}
   else{
    assert.equal(p.detail[2],.93*W);assert.equal(p.detail[2],p.detail[3]);
    assert.ok(p.detail[1]+p.detail[3]+.03*H<=p.context[1]+1e-8);
    assert.deepEqual(p.source,[Math.min(w-h,Math.max(0,w*.72-h/2)),0,h,h]);
    assert.ok(p.detailAlpha>=lastAlpha&&p.detailAlpha<=1);lastAlpha=p.detailAlpha;
    if(f>=12)assert.equal(p.detailAlpha,1);
   }
  }
  // No retained animation state: scrubbing backward restores old geometry.
  assert.deepEqual(contextDetailGeometry(w,h,clip,at(9*fps),fps,W,H),before);
  const later=contextDetailGeometry(w,h,clip,at(12*fps),fps,W,H);
  assert.deepEqual(contextDetailGeometry(w,h,clip,at(14*fps),fps,W,H),later);
  for(const focus_x of [0,1]){
   const c={...clip,effects:{...clip.effects,context_detail:{...clip.effects.context_detail,focus_x}}};
   assert.deepEqual(contextDetailGeometry(w,h,c,at(12*fps),fps,W,H).source,[focus_x===0?0:w-h,0,h,h]);
  }
 }
});
test('context/detail rejects unsafe geometry, malformed timing, aspect mismatch and other apertures',async()=>{
 const {contextDetailGeometry}=await import('../web/effects.mjs');
 const c=detailClip(),frame=(clip=c,w=1920,h=1080,W=1080,H=1920)=>contextDetailGeometry(w,h,clip,12,30,W,H);
 const change=(effect)=>({...c,effects:{...c.effects,...effect}});
 const anchor=(value)=>change({context_detail:{...c.effects.context_detail,...value}});
 assert.doesNotThrow(()=>frame(anchor({source_aspect:1.5}),1500,1000));
 assert.doesNotThrow(()=>frame(anchor({source_aspect:2.4}),2400,1000));
 assert.doesNotThrow(()=>frame(anchor({source_aspect:1.77})));
 for(const bad of [
  anchor({source_aspect:1.4}),anchor({source_aspect:2.41}),anchor({source_aspect:1.7}),anchor({source_aspect:Infinity}),anchor({focus_x:-.1}),anchor({focus_x:1.1}),anchor({focus_x:NaN}),
  anchor({anchor_offset_frames:89,anchor_frames:361}),anchor({anchor_offset_frames:420,anchor_frames:30}),anchor({anchor_offset_frames:240,anchor_frames:210}),anchor({anchor_frames:149}),anchor({anchor_offset_frames:300.5}),
  change({fit:'cover'}),change({ambient:false}),change({frame:true}),change({blur:.1}),change({crop_focus_x:.5}),change({crop_focus_y:.5}),change({crop_zoom:1}),change({inset:{x:0,y:0,width:1,height:1}}),change({active_picture:{top:.125,bottom:.875}}),change({foreground_panel:'square'}),
  {...c,asset_id:''},{...c,motion:'rise'},{...c,x:1},{...c,y:1},{...c,scale:1.01},{...c,rotation:1},{...c,duration:15.001},{...c,start:1.001},{...c,source_in:2.001},{...c,keyframes:[{property:'x',frame:0,value:0}]}
 ])assert.throws(()=>frame(bad),/Invalid context\/detail/);
 assert.throws(()=>frame(c,1920,1080,1920,1080),/Invalid context\/detail/);
 assert.throws(()=>frame(c,0,1080),/Invalid context\/detail/);
});
test('context/detail compositor draws only same loaded image, excludes both panels from ambient and preserves layer opacity',async()=>{
 const {drawSource,contextDetailGeometry}=await import('../web/effects.mjs');
 const doc=globalThis.document,scratch=[],draws=[],rects=[],clips=[];
 const stub={save(){},restore(){},translate(){},scale(){},rotate(){},fillRect(){},drawImage(...a){scratch.push(a)}};
 globalThis.document={createElement:()=>({getContext:()=>({...stub})})};
 try{
  const stack=[];
  const ctx={...stub,globalAlpha:1,filter:'none',
   save(){stack.push([this.globalAlpha,this.filter])},restore(){[this.globalAlpha,this.filter]=stack.pop()},
   beginPath(){},rect(...a){rects.push(a)},clip(rule){clips.push(rule)},drawImage(...args){draws.push({alpha:this.globalAlpha,args})}};
  const c=detailClip(),spec={fullBleed:true,canvasW:1080,canvasH:1920},loaded={nativeOriginalVideo:true,naturalWidth:1920,naturalHeight:1080};
  const render=f=>{draws.length=0;clips.length=0;rects.length=0;scratch.length=0;drawSource(ctx,loaded,c,c.start+f/30,30,spec,'#fff',1080);};
  render(299);assert.equal(draws.length,2);assert.deepEqual(draws[1],{alpha:.6,args:[loaded,...fitRect(1920,1080,'contain',1080,1920)]});
  const pre={draws:draws.map(d=>({...d})),rects:rects.slice(),clips:clips.slice()};
  render(309);
  const g=contextDetailGeometry(1920,1080,c,c.start+309/30,30,1080,1920);
  assert.equal(draws.length,3);assert.deepEqual(rects,[[-540,-960,1080,1920],[-540,-960,1080,1920],g.context,g.detail]);
  assert.deepEqual(clips,[undefined,'evenodd']);
  assert.equal(draws[0].alpha,.6);assert.deepEqual(draws[1],{alpha:.6,args:[loaded,...g.context]});
  assert.deepEqual(draws[2],{alpha:.6*g.detailAlpha,args:[loaded,...g.source,...g.detail]});
  assert.ok(g.detailAlpha>0&&g.detailAlpha<1);assert.equal(scratch[0][0],loaded);
  assert.equal(ctx.globalAlpha,1);assert.equal(stack.length,0);
  render(315);assert.equal(draws[2].alpha,.6);
  render(299);assert.deepEqual(draws,pre.draws);assert.deepEqual(rects,pre.rects);assert.deepEqual(clips,pre.clips);
  assert.throws(()=>drawSource(ctx,{naturalWidth:1920,naturalHeight:1080},c,12,30,spec,'#fff',1080),/original video/);
  assert.throws(()=>drawSource(ctx,loaded,c,12,30,{fullBleed:false,mediaScale:1,mediaY:960},'#fff',1080),/portrait full bleed/);
 }finally{globalThis.document=doc}
});
test('manual context/detail invalidation clears stale timing, source and geometry but allows opacity/color edits',async()=>{
 const {clearStaleContextDetail}=await import('../web/effects.mjs'),c=detailClip(),asset={id:'video',kind:'video'};
 for(const next of [{...c,duration:14},{...c,source_in:3},{...c,asset_id:'other'},{...c,motion:'rise'},{...c,scale:1.2},{...c,keyframes:[{property:'x',frame:0,value:10}]}])
  assert.equal(clearStaleContextDetail(c,next,asset).effects.context_detail,undefined);
 assert.equal(clearStaleContextDetail(c,c,{...asset,kind:'image'}).effects.context_detail,undefined);
 for(const next of [{...c,start:2},{...c,opacity:.8},{...c,effects:{...c.effects,contrast:1.1}},{...c,keyframes:[{property:'opacity',frame:0,value:.3}]}])
  assert.deepEqual(clearStaleContextDetail(c,next,asset).effects.context_detail,c.effects.context_detail);
});
