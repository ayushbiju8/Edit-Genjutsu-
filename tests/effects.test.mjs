import {test} from 'node:test';
import assert from 'node:assert/strict';
import {DEFAULT_EFFECTS,effectsOf,mediaLayers,fitRect,focusedFitRect,filterString,fadeKeys} from '../web/effects.mjs';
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
