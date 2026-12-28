import test from 'node:test';
import assert from 'node:assert/strict';
import {selectedSourceDefaults,sourceSearchRoute,parseKnownCommonsPageIds,scopedSubjectFitPayload,scopedSoundDesignPayload,scopedConciseEditPayload,conciseRecommendationReady,conciseDurationIssue} from '../web/sources.mjs';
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

test('concise edit opt-in requires two or three distinct local same-provider original sources',()=>{
 const stock=(id,source_id)=>({id,kind:'video',source:{source_id}});
 const p={assets:[stock('a','pexels:11'),stock('b','pexels:12'),stock('c','pexels:13'),stock('d','pexels:14'),stock('dup','pexels:11'),stock('e','commons-video:21'),stock('f','commons-video:22'),stock('bad','pexels:fake'),{id:'g',kind:'image',source:{source_id:'commons:1'}},{id:'h',kind:'video'}]};
 assert.deepEqual(scopedConciseEditPayload(p,['a','b'],'local',true),{scoped_concise_edit:true});
 assert.deepEqual(scopedConciseEditPayload(p,['b','a','c'],'local',true),{scoped_concise_edit:true});
 assert.deepEqual(scopedConciseEditPayload(p,['e','f'],'local',true),{scoped_concise_edit:true});
 for(const [ids,provider,requested] of [[['a'],'local',true],[['a','a'],'local',true],[['a','dup'],'local',true],[['a','b','c','d'],'local',true],[['a','e'],'local',true],[['a','bad'],'local',true],[['a','g'],'local',true],[['a','h'],'local',true],[['a','missing'],'local',true],[['a','b'],'freellm',true],[['a','b'],'local',false],[null,'local',true]]){
  assert.deepEqual(scopedConciseEditPayload(p,ids,provider,requested),{});
 }
});

test('concise auto import never substitutes nonrecommended or duplicate original sources',()=>{
 const stock=(id,source_id,duration=10)=>({id,source:{source_id},duration});
 const candidates=[stock('a','pexels:11'),stock('b','pexels:12'),stock('c','pexels:13'),stock('dup','pexels:11'),stock('other','commons-video:21'),stock('invalid','pexels:fake')];
 const ready=ids=>conciseRecommendationReady({candidates,recommended_ids:ids},'pexels');
 assert.equal(ready(['b','a']),true);
 assert.equal(ready(['b','a','c']),true);
 for(const invalid of [undefined,[],['a'],['a','a'],['a','missing'],['a','dup'],['a','other'],['a','invalid']])assert.equal(ready(invalid),false);
 assert.equal(conciseRecommendationReady({candidates:[stock('a','commons-video:1'),stock('b','commons-video:2')],recommended_ids:['a','b']},'commons-video'),true);
 assert.equal(conciseRecommendationReady({candidates,recommended_ids:['a','b']},'commons'),false);
 assert.deepEqual(sourceSearchRoute('pexels',15),{endpoint:'stock-video',fields:{target_duration:15}});
 assert.deepEqual(sourceSearchRoute('commons-video',15),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:15}});
});

test('concise recommendation precheck mirrors estimated frame capacity, not guaranteed imported duration',()=>{
 assert.equal(conciseDurationIssue([{duration:2.5},{duration:4.5}],30,15),null);
 assert.equal(conciseDurationIssue([{duration:1.5},{duration:3.5}],30,15),null);
 assert.match(conciseDurationIssue([{duration:1.5},{duration:3.5}],25,15),/1.5 seconds/);
 assert.equal(conciseDurationIssue([{duration:1.52},{duration:3.48}],25,15),null);
 assert.match(conciseDurationIssue([{duration:1.5},{duration:3.4}],30,15),/five-second/);
 assert.match(conciseDurationIssue([{duration:1.49},{duration:10}],30,15),/1.5 seconds/);
 assert.match(conciseDurationIssue([{duration:1.5},{duration:1.5},{duration:1.5}],30,15),/five-second/);
 assert.match(conciseDurationIssue([{duration:10},{duration:10}],30,4),/at least five/);
 const response={candidates:[{id:'a',duration:1.5,source:{source_id:'pexels:1'}},{id:'b',duration:3.4,source:{source_id:'pexels:2'}},{id:'c',duration:8,source:{source_id:'pexels:3'}}],recommended_ids:['a','b']};
 assert.equal(conciseRecommendationReady(response,'pexels',30,15),false); // do not replace b with c
});

test('known Commons file page IDs are explicit bounded safe numerical IDs only, never automatic fallback',()=>{
 assert.deepEqual(parseKnownCommonsPageIds(''),[]);
 assert.deepEqual(parseKnownCommonsPageIds('   '),[]);
 assert.deepEqual(parseKnownCommonsPageIds('123'),[123]);
 assert.deepEqual(parseKnownCommonsPageIds('123, 456 789'),[123,456,789]);
 assert.deepEqual(parseKnownCommonsPageIds('9007199254740991'),[Number.MAX_SAFE_INTEGER]);
 for(const input of ['0','-1','+1','01','1.0','1e3','0x12','1,1','1 2 3 4','1,','1,,2','1, ,2','9007199254740992','https://commons.wikimedia.org/wiki/File:X.webm','File:X.webm','１','1'.repeat(81),null,1]){
  assert.throws(()=>parseKnownCommonsPageIds(input),/one to three unique positive Commons file page IDs/);
 }
 assert.deepEqual(sourceSearchRoute('commons-video',45,'123, 456 789'),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:45,commons_page_ids:[123,456,789]}});
 assert.deepEqual(sourceSearchRoute('commons-video',45,''),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:45}});
 assert.throws(()=>sourceSearchRoute('commons-video',45,'123,123'),/unique positive/);
 assert.deepEqual(sourceSearchRoute('pexels',45,'123'),{endpoint:'stock-video',fields:{target_duration:45}});
 assert.deepEqual(sourceSearchRoute('commons',45,'123'),{endpoint:'sources',fields:{}});
});
