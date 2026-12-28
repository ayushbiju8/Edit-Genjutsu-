import test from 'node:test';
import assert from 'node:assert/strict';
import {selectedSourceDefaults,sourceSearchRoute,scopedSubjectFitPayload,scopedSoundDesignPayload} from '../web/sources.mjs';
const candidates=['a','b','c','d','e'].map(id=>({id}));
test('Commons auto/review defaults use only actual recommended opaque IDs in ranked order',()=>{
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['d','b','e']},'sources'),['d','b','e']);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['bad','d','d',null,'c','a','b']},'sources'),['d','c','a']);
 assert.deepEqual(selectedSourceDefaults({candidates},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:'d'},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:[]},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults(null,'sources'),[]);
});
test('Commons video is an explicitly selected stock route; Pexels and Commons stills are unchanged',()=>{
 assert.deepEqual(sourceSearchRoute('commons-video',45),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:45}});
 assert.deepEqual(sourceSearchRoute('pexels',45),{endpoint:'stock-video',fields:{target_duration:45}});
 assert.deepEqual(sourceSearchRoute('commons',45),{endpoint:'sources',fields:{}});
 for(const duration of [undefined,NaN,4,61,'45'])assert.deepEqual(sourceSearchRoute('commons-video',duration),{endpoint:'stock-video',fields:{provider:'commons-video'}});
 assert.throws(()=>sourceSearchRoute('unknown',45),/Unknown source provider/);
});
test('Commons videos use only valid ranked real opaque IDs; absent recommendations do not auto-import',()=>{
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['missing','d','b','d','e','a']},'commons-video'),['d','b','e']);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['missing']},'commons-video'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates},'commons-video'),[]);
});
test('Pexels uses ranked real opaque IDs, never first-three fallback',()=>{
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['d','e']},'stock-video'),['d','e']);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['d','bad','d','c','e','b']},'stock-video'),['d','c','e']);
 assert.deepEqual(selectedSourceDefaults({candidates},'stock-video'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:[]},'stock-video'),[]);
});


test('subject-safe stock fit requires explicit same-provider local stock video selection, never default/mixed',()=>{
 const stock=(id,source='pexels')=>({id,kind:'video',source:{source_id:`${source}:123`}});
 const project={assets:[stock('a'),stock('b'),{id:'c',kind:'image',source:{source_id:'commons:2'}},{id:'d',kind:'video'}, {...stock('e'),efhub_capture:{}},stock('f','commons-video'),stock('g','commons-video'),stock('h','commons'),{...stock('i','commons-video'),voiceover:{}}]};
 assert.deepEqual(scopedSubjectFitPayload(project,['a','b'],'local',true),{scoped_subject_fit:true});
 assert.deepEqual(scopedSubjectFitPayload(project,['f','g'],'local',true),{scoped_subject_fit:true});
 for(const [ids,provider,requested] of [[['a'],'local',false],[['a'],'freellm',true],[['a','c'],'local',true],[['a','f'],'local',true],[['h'],'local',true],[['i'],'local',true],[['d'],'local',true],[['e'],'local',true],[['missing'],'local',true],[['a','a'],'local',true],[null,'local',true],[[],'local',true]]){
  assert.deepEqual(scopedSubjectFitPayload(project,ids,provider,requested),{});
 }
});

test('sound design is optional local stock scope only',()=>{
 const p={assets:[{id:'a',kind:'video',source:{source_id:'pexels:123'}},{id:'b',kind:'video'},{id:'c',kind:'video',source:{source_id:'commons-video:123'}}]};
 assert.deepEqual(scopedSoundDesignPayload(p,['a'],'local',true),{scoped_sound_design:true});
 assert.deepEqual(scopedSoundDesignPayload(p,['c'],'local',true),{scoped_sound_design:true});
 assert.deepEqual(scopedSoundDesignPayload(p,['a','c'],'local',true),{});
 assert.deepEqual(scopedSoundDesignPayload(p,['a'],'local',false),{});
 assert.deepEqual(scopedSoundDesignPayload(p,['a'],'freellm',true),{});
 assert.deepEqual(scopedSoundDesignPayload(p,['a','b'],'local',true),{});
});
