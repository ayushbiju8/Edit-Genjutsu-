import test from 'node:test';
import assert from 'node:assert/strict';
import {frameContains,visibleClipAnchor,canvasPoint} from '../web/presence.mjs';
const rect=(left,top,right,bottom)=>({left,top,right,bottom,width:right-left,height:bottom-top});
test('clip time is half-open: an adjacent scene cannot retain a preview pointer',()=>{
 const c={start:1.5,duration:2};
 assert.equal(frameContains(c,1.499),false);
 assert.equal(frameContains(c,1.5),true);
 assert.equal(frameContains(c,3.499),true);
 assert.equal(frameContains(c,3.5),false);
});
test('timeline anchors a visible portion of a real target, not a hidden row or sticky column',()=>{
 const viewport=rect(100,200,540,410),labels=rect(100,200,185,410),panel=rect(100,166,540,410);
 assert.equal(visibleClipAnchor(rect(195,410,320,431),viewport,labels,panel),null);
 assert.equal(visibleClipAnchor(rect(108,220,180,241),viewport,labels,panel),null);
 const clipped=visibleClipAnchor(rect(120,210,230,232),viewport,labels,panel,0,9);
 assert.ok(clipped.x>=85&&clipped.x<=130);
 assert.ok(clipped.y>=44&&clipped.y<=66);
 assert.ok(visibleClipAnchor(rect(220,310,310,330),viewport,labels,panel,8,9).x>visibleClipAnchor(rect(220,310,310,330),viewport,labels,panel,0,9).x);
});
test('composition anchors honor object-fit letterbox and off-canvas motion',()=>{
 const panel=rect(100,20,500,420),box=rect(100,20,500,420);
 assert.deepEqual(canvasPoint({x:.5,y:.5},box,panel,540,960),{x:200,y:200});
 assert.deepEqual(canvasPoint({x:0,y:0},box,panel,540,960),{x:87.5,y:0});
 assert.equal(canvasPoint({x:1.01,y:.4},box,panel,540,960),null);
 assert.equal(canvasPoint({x:.5,y:-.01},box,panel,540,960),null);
});
