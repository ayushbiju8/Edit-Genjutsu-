import test from 'node:test';
import assert from 'node:assert/strict';
import {graphicPreset,validateGraphic,graphicHeight,graphicLayers,revealProgress,cardTransform,graphicAnchor,scaleMaximum,numberLabel,readableAccent} from '../web/graphics.mjs';

const card=()=>graphicPreset('graphic:comparison',90);
const clip=(g=card().spec)=>({id:'card',track:'Graphics',text:'Original values',graphic:g,start:0,duration:2,motion:'none',color:'#32ddba',scale:1,opacity:1,x:0,y:0,rotation:0});
test('well-formed presets and validation',()=>{
 const metric=graphicPreset('graphic:metric',1);
 assert.equal(metric.spec.entry_frames,0);assert.equal(metric.spec.kind,'metric');
 assert.equal(validateGraphic(metric.spec,metric.title),metric.spec);
 const {title,spec}=card();assert.equal(validateGraphic(spec,title),spec);
 for(const invalid of [{...spec,width:.9},{...spec,anchor_x:.9},{...spec,entry_frames:91},{...spec,layer:9},{...spec,unit:' %'},{...spec,items:[{label:'x',value:101},{label:'y',value:3}]},{...spec,items:[{label:'x',value:1.001},{label:'x',value:3}]}])assert.throws(()=>validateGraphic(invalid,title));
 assert.throws(()=>validateGraphic(spec,''));assert.equal(graphicPreset('legacy'),null);
});
test('frame-relative reveal is continuous on split or trim',()=>{
 const g={...card().spec,entry_frames:12,entry_ease:'linear'},c=clip(g);
 assert.equal(revealProgress(c,0,30),0);assert.ok(Math.abs(revealProgress(c,6/30,30)-.5)<1e-8);assert.equal(revealProgress(c,12/30,30),1);
 const right={...c,start:6/30,duration:1.8,motion_offset:6/30};
 for(let i=6;i<=12;i++)assert.equal(revealProgress(right,i/30,30),revealProgress(c,i/30,30));
});
test('stable layer sort includes legacy stamps without changing their order',()=>{
 const a=clip({...card().spec,layer:1}),b={...clip({...card().spec,layer:-1}),id:'below'},legacy={id:'legacy',track:'Graphics',start:0,duration:1},late={...a,id:'late',start:1};
 assert.deepEqual(graphicLayers([a,legacy,b,late],0).map(c=>c.id),['below','legacy','card']);
 assert.deepEqual(graphicLayers([a,legacy,b,late],1).map(c=>c.id),['below','card','late']);
});
test('zero baseline, exact labels, geometry and accessible accent',()=>{
 const g=card().spec;assert.equal(scaleMaximum(g),100);
 assert.equal(scaleMaximum({...g,unit:'kg',items:[{label:'a',value:35.5},{label:'b',value:75}]}),75);
 assert.equal(numberLabel(1000.25,'ms'),'1,000.25 ms');assert.equal(numberLabel(35.5,'%'),'35.5%');
 assert.equal(graphicHeight(g),278);assert.equal(graphicHeight(graphicPreset('graphic:metric').spec),304);
 const c=clip(g),tr=cardTransform(c,0,30);assert.equal(tr.x,540);assert.equal(tr.y,.63*1920);
 assert.equal(tr.scale,.78*1080/760);const anchor=graphicAnchor(c,0,30);assert.ok(anchor.x>.5&&anchor.y<.63);
 assert.equal(graphicAnchor({...c,opacity:0},0,30),null);
 assert.equal(readableAccent('#2fddbc','#15112b'),'#2fddbc');
 assert.notEqual(readableAccent('#15112b','#15112b'),'#15112b');
 assert.notEqual(readableAccent('#fbf4e7','#fbf4e7'),'#fbf4e7');
});
