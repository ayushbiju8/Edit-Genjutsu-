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
