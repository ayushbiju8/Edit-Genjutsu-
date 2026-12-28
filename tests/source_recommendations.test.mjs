import test from 'node:test';
import assert from 'node:assert/strict';
import {selectedSourceDefaults,sourceSearchRoute,parseKnownCommonsPageIds,scopedSubjectFitPayload,scopedSoundDesignPayload,scopedConciseEditPayload,conciseRecommendationReady,conciseDurationIssue,scopedCoherentEditPayload,coherentBriefIssue,coherentDurationIssue,coherentRecommendationIssue,scopedSourceArcPayload,sourceArcBriefIssue} from '../web/sources.mjs';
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

test('coherent opt-in requires one to three distinct local sources of the same strict stock provider',()=>{
 const stock=(id,source_id)=>({id,kind:'video',source:{source_id}});
 const project={assets:[stock('a','pexels:1'),stock('b','pexels:2'),stock('c','pexels:3'),stock('d','pexels:4'),stock('dup','pexels:1'),stock('e','commons-video:1'),stock('f','commons-video:2'),stock('bad','pexels:fake'),stock('zero','pexels:0'),stock('huge','commons-video:9223372036854775808'),stock('over','pexels:18446744073709551616'),{...stock('voice','pexels:6'),voiceover:{}},{...stock('efhub','pexels:7'),efhub_capture:{}}]};
 assert.deepEqual(scopedCoherentEditPayload(project,['a'],'local',true),{scoped_coherent_edit:true});
 assert.deepEqual(scopedCoherentEditPayload(project,['b','a','c'],'local',true),{scoped_coherent_edit:true});
 assert.deepEqual(scopedCoherentEditPayload(project,['e','f'],'local',true),{scoped_coherent_edit:true});
 assert.deepEqual(scopedCoherentEditPayload(project,['a'],'local'),{});
 for(const [ids,provider,requested] of [[['a'],'local',false],[['a'],'local',1],[['a'],'freellm',true],[[], 'local',true],[null,'local',true],[['a','b','c','d'],'local',true],[['a','e'],'local',true],[['a','dup'],'local',true],[['a','a'],'local',true],[['missing'],'local',true],[['voice'],'local',true],[['efhub'],'local',true],[['zero'],'local',true],[['bad'],'local',true],[['huge'],'local',true],[['over'],'local',true]]){
  assert.deepEqual(scopedCoherentEditPayload(project,ids,provider,requested),{});
 }
 assert.deepEqual(scopedConciseEditPayload(project,['a'],'local',true),{});
 assert.deepEqual(scopedConciseEditPayload(project,['a'],'local',true,true),{scoped_concise_edit:true});
 assert.deepEqual(scopedConciseEditPayload(project,['a'],'local',false,true),{});
 assert.deepEqual(scopedConciseEditPayload(project,['a','e'],'local',true,true),{});
});
test('coherent brief requires literal time-lapse token, compatible scope and no selected audio',()=>{
 for(const brief of ['plant timelapse','TIMELAPSE of a seed','growth time lapse','plant time-lapse'])assert.equal(coherentBriefIssue(brief),null);
 for(const brief of ['plant growth','timelapses','retimelapse','time lapse2',''])assert.match(coherentBriefIssue(brief),/explicit time-lapse/);
 for(const brief of ['timelapse use all source clips','time lapse include every source','time-lapse keep source order','timelapse preserve the original source order','timelapse no cuts','timelapse keep whole footage','timelapse keep the entire original','timelapse uncut','timelapse do not trim'])assert.match(coherentBriefIssue(brief),/conflicts/);
 assert.match(coherentBriefIssue('plant timelapse',true),/audio/);
 assert.equal(coherentBriefIssue('plant timelapse exact duration'),null);
 assert.match(coherentBriefIssue('plant timelapse exact duration',false,true),/exact-duration/);
});
test('coherent readiness is based on one original capacity, not pooled media length',()=>{
 const stock=(id,source_id,duration)=>({id,source:{source_id},duration});
 const candidates=[stock('a','commons-video:1',18.919),stock('b','commons-video:2',9.766),stock('c','commons-video:3',4),stock('dup','commons-video:1',22),stock('other','pexels:2',30)];
 const ready=(ids,target=15,concise=false)=>coherentRecommendationIssue({candidates,recommended_ids:ids},'commons-video',30,target,concise);
 assert.equal(ready(['a','b']),null);
 assert.equal(ready(['a']),null);
 assert.match(ready(['a','b'],30),/exact target/); // no pooling durations
 assert.equal(ready(['a','b'],30,true),null);
 assert.equal(ready(['b'],30,true),null);
 assert.match(ready(['b'],15),/exact target/);
 assert.match(ready(['c'],15,true),/five seconds/);
 assert.match(ready(['a','dup']),/distinct/);
 assert.match(ready(['a','other']),/selected stock provider/);
 for(const ids of [undefined,[],['a','a'],['a','missing'],['a','b','c','other']])assert.match(ready(ids),/distinct/);
 assert.match(coherentRecommendationIssue({candidates:[...candidates,candidates[0]],recommended_ids:['a']},'commons-video'),/distinct/);
 assert.equal(coherentDurationIssue([{duration:5}],30,15,true),null);
 assert.match(coherentDurationIssue([{duration:4.999}],30,15,true),/five seconds/);
 assert.match(coherentDurationIssue([{duration:3},{duration:3}],30,15,true),/five seconds/);
 assert.match(coherentDurationIssue([{duration:15},{duration:NaN}],30,15),/eligible/);
 assert.equal(coherentDurationIssue([{duration:4},{duration:15}],30,15),null);
 // No fetch metadata changes: local flags are sent only to Generate.
 assert.deepEqual(sourceSearchRoute('commons-video',15,'123'),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:15,commons_page_ids:[123]}});
});

// Mirrored in model.rs coherent stock scope tests.
test("coherent brief token and punctuation policy matches server cases",()=>{
 for(const b of ["plant timelapse","plant time-lapse","plant time lapse","TIMELAPSE of a seed","Time-lapse—germination","(Timelapse), plant","plant timelapse exact duration","timelapse only one plant","timelapse use only one source","timelapse in order to show growth"])assert.equal(coherentBriefIssue(b),null,b);
 for(const b of ["plant growth","retimelapse","timelapses","time lapse2","time/lapse","time.lapse","time  lapse","time–lapse","my_timelapse","étimelapse","no time-lapse","not a timelapse","without timelapse","without time/lapse timelapse","avoid time-lapse","don’t use timelapse","do not use time lapse","timelapse use every clip","timelapse retain both","timelapse all clips must appear","timelapse no cuts","timelapse no-cuts","timelapse keep whole footage","timelapse preserve the original source order","timelapse keep intro","timelapse preserve the existing intro","timelapse keep original title","timelapse full-length","timelapse no trimming","timelapse don’t trim","timelapse keep the order","timelapse preserve sequence","timelapse original order","timelapse entire video","timelapse use the two clips","timelapse include the three originals","timelapse retain full source","timelapse keep the ending","timelapse preserve final frame","timelapse use only the first source","timelapse only lettuce clip","timelapse only source 2"])assert.ok(coherentBriefIssue(b),b);
 for(const b of ["timelapse exact duration","timelapse keep the duration","timelapse don’t shorten"]){assert.equal(coherentBriefIssue(b),null,b);assert.match(coherentBriefIssue(b,false,true),/exact-duration/,b)}
});


test('coherent concise readiness still needs only one 5s original, not the 15s upper bound or pooled sources',()=>{
 for(const target of [5,6,9,15,30,60]){
  assert.equal(coherentDurationIssue([{duration:5}],30,target,true),null);
  assert.match(coherentDurationIssue([{duration:4.99},{duration:4.99}],30,target,true),/five seconds/);
 }
 for(const target of [5,6,9,15,30,60]){
  assert.equal(coherentDurationIssue([{duration:target}],30,target,false),null);
  assert.match(coherentDurationIssue([{duration:target-1/30}],30,target,false),/exact target/);
 }
 // A 15-second original cannot satisfy a 30-second exact target, and an
 // explicitly requested shorter result can. Standard concise is unchanged.
 assert.match(coherentDurationIssue([{duration:15}],30,30,false),/exact target/);
 assert.equal(coherentDurationIssue([{duration:15}],30,30,true),null);
 assert.equal(conciseDurationIssue([{duration:2.5},{duration:4.5}],30,15),null);
 assert.match(coherentBriefIssue('plant timelapse exact duration',false,true),/exact-duration/);
});

test('original source arc is a second explicit coherent local stock opt-in',()=>{
 const stock=(id,source_id)=>({id,kind:'video',source:{source_id}});
 const project={assets:[stock('a','pexels:1'),stock('b','pexels:2'),stock('c','commons-video:1'),stock('dup','pexels:1'),stock('bad','pexels:fake')]};
 assert.deepEqual(scopedSourceArcPayload(project,['a'],'local',true,true),{scoped_source_arc:true});
 assert.deepEqual(scopedSourceArcPayload(project,['a','b'],'local',true,true),{scoped_source_arc:true});
 for(const [ids,provider,requested,coherent] of [[['a'],'local',false,true],[['a'],'local',true,false],[['a'],'local',true,undefined],[['a'],'local',1,true],[['a'],'local',true,1],[['a'],'freellm',true,true],[['a','dup'],'local',true,true],[['a','c'],'local',true,true],[['bad'],'local',true,true],[['missing'],'local',true,true]]){
  assert.deepEqual(scopedSourceArcPayload(project,ids,provider,requested,coherent),{});
 }
 assert.deepEqual(scopedSourceArcPayload(project,['a'],'local'),{});
 // No new external query or lookup fields; this flag goes to Generate only.
 assert.deepEqual(sourceSearchRoute('commons-video',15,'123'),{endpoint:'stock-video',fields:{provider:'commons-video',target_duration:15,commons_page_ids:[123]}});
});
test('source-arc brief reuses coherent restrictions and rejects a conflicting continuous-shot request',()=>{
 assert.equal(sourceArcBriefIssue('plant timelapse, chronological visual progression'),null);
 assert.match(sourceArcBriefIssue('plant timelapse',true),/audio/);
 assert.match(sourceArcBriefIssue('plant timelapse keep all clips'),/conflicts/);
 assert.match(sourceArcBriefIssue('plant timelapse no cuts'),/conflicts/);
 assert.match(sourceArcBriefIssue('plant timelapse original order'),/conflicts/);
 assert.match(sourceArcBriefIssue('plant timelapse exact duration',false,true),/exact-duration/);
 assert.equal(sourceArcBriefIssue('plant timelapse exact duration'),null);
 for(const brief of ['timelapse single shot','timelapse one continuous shot','timelapse uninterrupted','timelapse no-jump-cuts','timelapse no scene changes','timelapse without cuts','timelapse no discontinuities','timelapse no hard cuts','timelapse no transitions','timelapse one shot','timelapse single take','timelapse one take','timelapse continuous take','timelapse without transitions','timelapse without hard cuts','timelapse without scene changes','timelapse no cutaways']){
  assert.match(sourceArcBriefIssue(brief),/continuous-shot/);
 }
 // Arc never implicitly opts into concise or changes duration readiness.
 assert.deepEqual(scopedConciseEditPayload({assets:[{id:'a',kind:'video',source:{source_id:'pexels:1'}}]},['a'],'local',false,true),{});
 assert.match(coherentDurationIssue([{duration:8}],30,15,false),/exact target/);
 assert.equal(coherentDurationIssue([{duration:8}],30,15,true),null);
});
