import test from 'node:test';
import assert from 'node:assert/strict';
import {audioRoles,trackForAsset,waveformPath,audioGainAt} from '../web/audio.mjs';
test('role defaults respect saved audio tracks and legacy first import',()=>{
 const assets=[{id:'a',kind:'audio'},{id:'b',kind:'audio'},{id:'image',kind:'image'}];
 assert.deepEqual(audioRoles({assets,clips:[]}),{a:'narration',b:'ignore'});
 const p={assets,clips:[{asset_id:'b',track:'Music'}]};
 assert.deepEqual(audioRoles(p),{a:'ignore',b:'music'});
 assert.equal(trackForAsset(p,assets[1]),'Music');
});
test('waveform path represents real peaks, not random decoration',()=>{
 const path=waveformPath([0,.25,1]);assert.equal(path,'M0.5,9.80V10.20M1.5,5.50V14.50M2.5,1.00V19.00');
 assert.equal(waveformPath([]),'');
});

test('preview gain matches linear clip-local fade envelope and bounded timeline',()=>{
 const c={volume:.8,duration:5,fade_in:1,fade_out:2};
 assert.equal(audioGainAt(c,-.1),0);
 assert.ok(Math.abs(audioGainAt(c,.5)-.4)<1e-12);
 assert.equal(audioGainAt(c,1),.8);
 assert.equal(audioGainAt(c,3),.8);
 assert.ok(Math.abs(audioGainAt(c,4)-.4)<1e-12);
 assert.equal(audioGainAt(c,5),0);
 assert.equal(audioGainAt({volume:.75,duration:1},.5),.75);
});

test('generated scene narration is not inferred as a new edit narrator',()=>{
 const generated=Array.from({length:5},(_,i)=>({id:'g'+i,kind:'audio',voiceover:{engine:'piper',synthetic:true,processing:{version:1}}}));
 const cloud={id:'cloud',kind:'audio',voiceover:{engine:'elevenlabs',synthetic:true}};
 const speech={id:'speech',kind:'audio'},music={id:'music',kind:'audio'};
 const assets=[...generated,cloud,speech,music];
 const clips=[...generated,cloud].map(a=>({asset_id:a.id,track:'Voice'}));
 const defaults=Object.fromEntries([...generated,cloud].map(a=>[a.id,'ignore']));
 assert.deepEqual(audioRoles({assets,clips}),{...defaults,speech:'ignore',music:'ignore'});
 assert.deepEqual(audioRoles({assets,clips:[]}),{...defaults,speech:'narration',music:'ignore'});
 assert.deepEqual(audioRoles({assets,clips:[...clips,{asset_id:'speech',track:'Voice'},{asset_id:'music',track:'Music'}]}),{...defaults,speech:'narration',music:'music'});
 assert.equal(trackForAsset({assets,clips},generated[0]),'Voice'); // manual timeline use remains possible
});

test('locally generated cut accent banks never become automatic narration or SFX',()=>{
 const id='a'.repeat(32),generated={id,kind:'audio',name:'Original air texture and cut accents (local)',url:`/media/${id}.wav`},speech={id:'speech',kind:'audio'};
 assert.deepEqual(audioRoles({assets:[generated,speech],clips:[{asset_id:id,track:'SFX'}]}),{[id]:'ignore',speech:'ignore'});
 assert.deepEqual(audioRoles({assets:[generated,speech],clips:[]}),{[id]:'ignore',speech:'narration'});
});
