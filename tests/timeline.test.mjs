import test from 'node:test';
import assert from 'node:assert/strict';
import {toFrame,zoomFactor,frameAtPixel,rulerSteps,frameLabel,clipFrames,snapFrames,dragClipFrames} from '../web/timeline.mjs';

test('zoom and frame remapping use world pixels, never viewport width',()=>{
    assert.equal(zoomFactor(0),1);
    assert.equal(zoomFactor(2),2);
    assert.equal(zoomFactor(8),16);
    assert.equal(zoomFactor(999),16);
    assert.equal(frameAtPixel(237.9,1800,450),59);
    assert.equal(frameAtPixel(1800,1800,450),449);
    assert.equal(frameAtPixel(-50,1800,450),0);
});
test('ruler ticks remain legible and subsecond labels are exact',()=>{
    assert.deepEqual(rulerSteps(450,30,900),{major:60,minor:5});
    const scale=rulerSteps(450,30,14400);
    assert.equal(scale.major,3);
    assert.equal(scale.minor,1);
    assert.equal(frameLabel(30,30),'1s');
    assert.equal(frameLabel(33,30),'00:01:03');
});
test('clip boundaries and actual playhead are the only snap targets',()=>{
    const p={duration:10,fps:30,clips:[{id:'a',start:1,duration:2},{id:'b',start:3,duration:1.5}]};
    assert.deepEqual(clipFrames(p.clips[0],p.fps),{start:30,end:90});
    assert.deepEqual(snapFrames(p,'a',2.7),[0,81,90,135,300]);
});
test('move snaps either edge without changing clip length; no snap still means integer frame',()=>{
    const base={start:20,end:50,total:120,points:[0,65,99,120],threshold:3};
    assert.deepEqual(dragClipFrames({...base,delta:13.2}),{start:35,end:65,snap:65});
    assert.deepEqual(dragClipFrames({...base,delta:60.8}),{start:81,end:111,snap:null});
    assert.deepEqual(dragClipFrames({...base,delta:13.2,threshold:0}),{start:33,end:63,snap:null});
    assert.deepEqual(dragClipFrames({...base,delta:999}),{start:90,end:120,snap:120});
    assert.deepEqual(dragClipFrames({...base,delta:-999}),{start:0,end:30,snap:0});
});
test('inward trim preserves opposite edge and at least one frame',()=>{
    const base={start:20,end:50,total:120,points:[0,29,44,49,120],threshold:2};
    assert.deepEqual(dragClipFrames({...base,delta:8,edge:'left'}),{start:29,end:50,snap:29});
    assert.deepEqual(dragClipFrames({...base,delta:-5,edge:'right'}),{start:20,end:44,snap:44});
    assert.deepEqual(dragClipFrames({...base,delta:999,edge:'left'}),{start:49,end:50,snap:49});
    assert.deepEqual(dragClipFrames({...base,delta:-999,edge:'left',threshold:0}),{start:20,end:50,snap:null});
    assert.deepEqual(dragClipFrames({...base,delta:999,edge:'right',threshold:0}),{start:20,end:50,snap:null});
});
