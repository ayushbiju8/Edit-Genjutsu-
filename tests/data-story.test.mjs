import {test} from 'node:test';
import assert from 'node:assert/strict';
import {validateDataStory,publicDataSourceUrl,dataStoryApproval,reviewedDataStoryPayload,syntheticDataStory,MAX_DATA_STORY_IMPORT_BYTES} from '../web/data-story.mjs';
import {setAutoNarrationAvailable,syncAutoNarrationControl,takeAutoNarrationIntent} from '../web/voiceover.mjs';
const sample=()=>({title:'Fictional comparison',metric:'Measured output',unit:'units',as_of:'Synthetic fixture',rows:[
 {label:'Alpha',value:12.25,source_title:'Original fixture A',source_url:'https://www.iana.org/domains/reserved'},
 {label:'Beta',value:0,source_title:'Original fixture B'}
]});
test('validated values, same exact unit, supplied source strings and optional fields',()=>{
 const data=sample();assert.deepEqual(validateDataStory(data),data);
 data.rows[0].label=' Alpha ';data.title=' Fictional comparison ';
 assert.equal(validateDataStory(data).rows[0].label,'Alpha');
 data.rows[0].source_url='';data.as_of='';const normalized=validateDataStory(data);
 assert.equal('as_of' in normalized,false);assert.equal('source_url' in normalized.rows[0],false);
 assert.equal(MAX_DATA_STORY_IMPORT_BYTES,16384);
 assert.ok(syntheticDataStory().rows.every(row=>/synthetic/i.test(row.source_title)));
});
test('reject unsupported fields, nonnumeric decimals, range, row count, duplicates, bidi',()=>{
 for(const change of [
  d=>{d.other=true},d=>{d.rows[0].other=true},d=>{d.rows=[]},d=>{d.rows=d.rows.concat(d.rows,d.rows)},
  d=>{d.rows[0].value='12.25'},d=>{d.rows[0].value=NaN},d=>{d.rows[0].value=Infinity},d=>{d.rows[0].value=-1},
  d=>{d.rows[0].value=1e10},d=>{d.rows[0].value=1.234},d=>{d.rows[1].label=' alpha '},
  d=>{d.title='x'.repeat(43)},d=>{d.metric='bad\u202E'},d=>{d.rows[0].label='x'.repeat(21)},d=>{d.rows[0].source_title=''},
  d=>{d.unit='%' ; d.rows[0].value=101},d=>{d.unit=''},d=>{d.unit='x'.repeat(13)},d=>{d.as_of='x'.repeat(41)}
 ]){const d=sample();change(d);assert.throws(()=>validateDataStory(d),JSON.stringify(d));}
 const d=sample();d.unit='%';d.rows[0].value=100;assert.equal(validateDataStory(d).rows[0].value,100);
});
test('source URLs are bounded literal HTTPS public DNS strings, never fetched or canonicalized',()=>{
 for(const u of ['http://www.iana.org','https://u:p@www.iana.org','https://www.iana.org:443','https://127.0.0.1/a','https://[::1]/a','https://foo.local','https://foo.example','https://example.invalid','https://localhost','https://a.test/a','https://www.iana.org./a','HTTPS://www.iana.org','https://www.iana.org/é','https://www.iana.org/a b','https://www.iana.org\\foo','https://www.iana.org/'+ 'x'.repeat(512)])assert.throws(()=>publicDataSourceUrl(u),u);
 const exact='https://www.iana.org/domains/reserved?foo=bar#section';assert.equal(publicDataSourceUrl(exact),exact);
 assert.equal(publicDataSourceUrl(''),undefined);
});
test('review approval binds exact snapshot and active project revision',()=>{
 const d=sample(),context={projectId:'p',revision:8},review=dataStoryApproval(d,context);
 assert.deepEqual(reviewedDataStoryPayload(d,review,context),{data_story:d,data_story_confirmed:true,data_story_project_id:'p',data_story_revision:8});
 assert.throws(()=>reviewedDataStoryPayload(d,review,{...context,revision:9}),/current project revision/);
 assert.throws(()=>reviewedDataStoryPayload(d,review,{...context,projectId:'other'}),/current project revision/);
 assert.throws(()=>reviewedDataStoryPayload(d,null,context),/current project revision/);
 d.rows[0].value=12.5;assert.throws(()=>reviewedDataStoryPayload(d,review,context),/current project revision/);
});
test('Data Story narrator opt-in is local, one-shot, and never crosses themes',()=>{
 const fact={checked:false,disabled:true},data={checked:false,disabled:true},review={checked:false,disabled:false};
 globalThis.document={getElementById:id=>({factAutoNarrate:fact,dataAutoNarrate:data,dataStoryReview:review})[id]??null};
 setAutoNarrationAvailable(false);assert.equal(data.disabled,true);
 setAutoNarrationAvailable(true);assert.equal(data.disabled,true);
 review.checked=true;syncAutoNarrationControl(false);assert.equal(data.disabled,false);
 data.checked=true;assert.equal(takeAutoNarrationIntent(false,true),true);assert.equal(data.checked,false);
 assert.equal(takeAutoNarrationIntent(false,true),false);
 fact.checked=true;assert.equal(takeAutoNarrationIntent(false,true),false);assert.equal(fact.checked,false);
 data.checked=true;assert.equal(takeAutoNarrationIntent(true,false),false);assert.equal(data.checked,false);
 review.checked=false;data.checked=true;syncAutoNarrationControl(false);assert.equal(data.checked,false);assert.equal(data.disabled,true);
 setAutoNarrationAvailable(false);delete globalThis.document;
});
