import test from 'node:test';
import assert from 'node:assert/strict';
import {referenceSelection,referenceCandidates,styleProfileRows,referenceRhythmSummary,referenceTransitionMixSummary} from '../web/reference-edit.mjs';
const p={assets:[{id:'a',kind:'video'},{id:'b',kind:'video'},{id:'x',kind:'video',source:{kind:'remote'}},{id:'y',kind:'video',efhub_capture:{}},{id:'z',kind:'audio'}]};
test('distinct imported local video IDs, explicit authorization and audio defaults',()=>{
 assert.deepEqual(referenceCandidates(p).map(a=>a.id),['a','b']);
 assert.throws(()=>referenceSelection(p,'a','a',true,true));
 assert.throws(()=>referenceSelection(p,'a','b'));
 assert.throws(()=>referenceSelection(p,'x','b',true,true));
 assert.deepEqual(referenceSelection(p,'a','b',undefined,true),{reference_asset_id:'a',footage_asset_id:'b',reference_authorized:true,preserve_original_audio:true});
 assert.equal(referenceSelection(p,'a','b',false,true).preserve_original_audio,false);
 assert.equal(referenceSelection(p,'a','b',true,true,true).reference_soft_backdrop,true);
 assert.equal(referenceSelection(p,'a','b',true,true,false).reference_soft_backdrop,undefined);
 assert.throws(()=>referenceSelection(p,'a','b',true,false,true));
});
test('measured profile fields only, no guessed style',()=>{
 const rows=Object.fromEntries(styleProfileRows({display_aspect:'9:16',duration_seconds:12.5,cadence:{median_shot_seconds:1,shots_per_minute:60},look:{brightness:.6,contrast:.5,saturation:.2,global_motion:.03,motion_samples:20},sample_count:30,sampling_fps:2}));
 assert.equal(rows.Aspect,'9:16');assert.equal(rows.Duration,'12.50 s');assert.match(rows.Pacing,/1.00 s median/);assert.match(rows.Motion,/0.03/);assert.match(rows.Sampling,/30 frames/);
});
test('optional measured transition character is aggregate and labeled as evidence',()=>{
 const prior=Object.fromEntries(styleProfileRows({}));assert.equal(prior['Transition character'],'Not measured confidently');
 const rows=Object.fromEntries(styleProfileRows({transitions:{abrupt_candidates:2,fade_dip_candidates:1,dissolve_candidates:3,confidence:.70}}));
 assert.equal(rows['Transition character'],'2 abrupt · 1 fade/dip · 3 dissolve · evidence 0.70');
});

test('rhythm row reports only measured aggregate evidence, not beat detection or adoption',()=>{
 const rhythm={cut_count:5,matched_cuts:4,chance_fraction:.3,confidence:.5};
 const row=Object.fromEntries(styleProfileRows({rhythm}))['Cut/onset coupling'];
 assert.equal(row,'4/5 estimated cuts near audio onsets · chance coverage 30% · evidence 0.50');
 assert.doesNotMatch(row,/beat|applied|aligned|timestamps/i);
 assert.equal(Object.fromEntries(styleProfileRows({}))['Cut/onset coupling'],'No confident cut/onset coupling measured');
 for(const invalid of [null,{...rhythm,cut_count:3},{...rhythm,matched_cuts:6},{...rhythm,matched_cuts:2},{...rhythm,chance_fraction:.7},{...rhythm,confidence:.9},{...rhythm,confidence:.36},{...rhythm,confidence:NaN},{...rhythm,chance_fraction:-.1}]){
  assert.equal(referenceRhythmSummary(invalid),'No confident cut/onset coupling measured');
 }
 assert.match(referenceRhythmSummary({cut_count:5,matched_cuts:5,chance_fraction:.04,confidence:.85}),/5\/5.*evidence 0.85/);
});

test('mixed transition hint requires repeated evidence in both families and all interior boundaries',()=>{
 const profile={cadence:{cut_candidates:4},transitions:{abrupt_candidates:2,fade_dip_candidates:1,dissolve_candidates:1,confidence:.6}};
 const summary=Object.fromEntries(styleProfileRows(profile))['Transition mix'];
 assert.equal(summary,'2/4 gradual (~50%) · 2 abrupt; potential native dissolve target, subject to safe raw handles');
 assert.equal(Object.fromEntries(styleProfileRows(profile))['Transition character'],'2 abrupt · 1 fade/dip · 1 dissolve · evidence 0.60');
 assert.match(referenceTransitionMixSummary({cadence:{cut_candidates:5},transitions:{...profile.transitions,dissolve_candidates:2}}),/3\/5 gradual \(~60%\)/);
 const fallback='No qualifying mix · normal transition policy';
 for(const invalid of [{}, {...profile,cadence:{cut_candidates:3}}, {...profile,transitions:{...profile.transitions,confidence:.59}}, {...profile,transitions:{...profile.transitions,confidence:NaN}}, {...profile,transitions:{...profile.transitions,abrupt_candidates:1,dissolve_candidates:2}}, {...profile,transitions:{...profile.transitions,abrupt_candidates:3,dissolve_candidates:0}}, {...profile,transitions:{...profile.transitions,abrupt_candidates:1.5,dissolve_candidates:1.5}}])assert.equal(referenceTransitionMixSummary(invalid),fallback);
 assert.doesNotMatch(summary,/already|applied|exact order|copied/i);
});
