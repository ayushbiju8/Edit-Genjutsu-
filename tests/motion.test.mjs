import test from 'node:test';
import assert from 'node:assert/strict';
import {LINEAR,CURVES,bezier,motion,sampleProperty,frameContains} from '../web/motion.mjs';
test('exact values on local frames; easing differs from linear',()=>{
 const c={start:4,scale:1,motion:'none',keyframes:[{property:'scale',frame:0,value:1,curve:CURVES.ease_out},{property:'scale',frame:30,value:2,curve:LINEAR}]};
 assert.equal(motion(c,4,30).s,1);assert.equal(motion(c,5,30).s,2);
 assert.ok(motion(c,4.5,30).s>1.5);assert.equal(motion(c,6,30).s,2);
});
test('untouched defaults and keyed opacity override preset',()=>{
 const c={start:0,x:31,motion:'rise',opacity:.8,keyframes:[{property:'opacity',frame:0,value:.5,curve:LINEAR},{property:'opacity',frame:30,value:1,curve:LINEAR}]};
 const m=motion(c,.5,30);assert.ok(Math.abs(m.alpha-.75)<1e-8);assert.equal(m.x,31);
});
test('implicit frame zero, hold after last and rotation',()=>{
 const c={start:1,rotation:0,motion:'none',keyframes:[{property:'rotation',frame:30,value:90,curve:LINEAR}]};
 assert.ok(Math.abs(sampleProperty(c,'rotation',15)-45)<1e-8);
 assert.ok(Math.abs(motion(c,2,30).rotation-Math.PI/2)<1e-8);
 assert.equal(sampleProperty(c,'rotation',90),90);
});
test('custom curves deterministic and bounded',()=>{
 const c=[.1,.25,.7,.9];let prev=-1;
 for(let i=0;i<=100;i++){const y=bezier(c,i/100);assert(y>=prev);assert(y>=0&&y<=1);prev=y}
});

test('half-open frame membership tolerates persisted f64 boundary drift',()=>{
 const a={start:0.23333333333333336,duration:13/30},b={start:0.6666666666666667,duration:3/30};
 assert.equal(frameContains(a,6/30),false);
 assert.equal(frameContains(a,7/30),true);
 assert.equal(frameContains(a,19/30),true);
 assert.equal(frameContains(a,20/30),false);
 assert.equal(frameContains(b,20/30),true);
 assert.equal(frameContains(b,23/30),false);
});

test('crop keyframes use clip-local frame and independent layer transform',async()=>{
 const {localFrame,sampleProperty,motion}=await import('../web/motion.mjs');
 const c={start:3.2,motion:'none',motion_offset:8,x:12,scale:1.2,effects:{crop_focus_x:.2,crop_zoom:1.1},keyframes:[{property:'crop_focus_x',frame:30,value:.8},{property:'crop_zoom',frame:30,value:1.18}]};
 assert.equal(localFrame(c,3.7,30),15);
 assert.ok(Math.abs(sampleProperty(c,'crop_focus_x',15)-.5)<1e-6);
 assert.ok(Math.abs(sampleProperty(c,'crop_zoom',15)-1.14)<1e-6);
 assert.equal(motion(c,3.7,30).x,12);assert.equal(motion(c,3.7,30).s,1.2);
});
