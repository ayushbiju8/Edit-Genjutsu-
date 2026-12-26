import test from 'node:test';
import assert from 'node:assert/strict';
import {audioRoles,trackForAsset,waveformPath} from '../web/audio.mjs';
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
