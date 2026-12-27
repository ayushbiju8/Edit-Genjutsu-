import {test} from 'node:test';
import assert from 'node:assert/strict';
import {canonicalWikidataLink,chooseExactCandidate,sameReviewedFactPack,recommendedPhotoIds,validExactQid} from '../web/topic-research.mjs';
test('only canonical Wikidata entity and property URLs become links',()=>{
 assert.equal(canonicalWikidataLink('https://www.wikidata.org/wiki/Q123'),'https://www.wikidata.org/wiki/Q123');
 assert.equal(canonicalWikidataLink('https://www.wikidata.org/wiki/Q123#P571'),'https://www.wikidata.org/wiki/Q123#P571');
 for(const url of ['javascript:alert(1)','https://evil.example/wiki/Q123','https://www.wikidata.org.evil.example/wiki/Q123','http://www.wikidata.org/wiki/Q123','https://user@www.wikidata.org/wiki/Q123','https://www.wikidata.org/wiki/Special:Redirect?url=evil','https://www.wikidata.org/wiki/Q123#foo'])assert.equal(canonicalWikidataLink(url),null);
});
test('exact automatic selection only uses unique valid server identity',()=>{
 const candidates=[{id:'a'},{id:'b'}];
 assert.equal(chooseExactCandidate({candidates,exact_match_id:'b'}),'b');
 assert.equal(chooseExactCandidate({candidates}),null);
 assert.equal(chooseExactCandidate({candidates,exact_match_id:'x'}),null);
 assert.equal(chooseExactCandidate({candidates:[{id:'b'},{id:'b'}],exact_match_id:'b'}),null);
});

test('rebind only if all factual/provenance data identical, ignoring transient fields',()=>{
 const a={id:'old',topic:'User query',retrieved_unix_seconds:1,entity_id:'Q42',label:'X',entity_revision:8,source_url:'https://www.wikidata.org/wiki/Q42',license:'CC0',facts:[{id:'fact_1',value:'100',reference_count:1,reference_urls:['https://source.example']}]};
 const b={...a,id:'new',topic:'X',retrieved_unix_seconds:2};
 assert.ok(sameReviewedFactPack(a,b));
 assert.equal(sameReviewedFactPack(a,{...b,entity_revision:9}),false);
 assert.equal(sameReviewedFactPack(a,{...b,facts:[{...a.facts[0],value:'101'}]}),false);
 assert.equal(sameReviewedFactPack(a,{...b,facts:[{...a.facts[0],reference_urls:['https://other.example']}]}),false);
 assert.equal(sameReviewedFactPack(a,{...b,entity_id:'Q999'}),false);
});
test('photo recommendations must be existing unique opaque candidate IDs',()=>{
 assert.deepEqual(recommendedPhotoIds({candidates:[{id:'a'},{id:'b'},{id:'c'},{id:'d'}],recommended_ids:['c','x','c','b','d','a']}),['c','b','d']);
 assert.deepEqual(recommendedPhotoIds({candidates:[{id:'a'}]}),[]);
});

test('exact QID mode accepts one canonical public item identifier only',()=>{
 for(const q of ['Q1','Q243','Q123456789012',' Q243 '])assert.ok(validExactQid(q));
 for(const q of ['Q','Q0','Q0243','q243','P243','Q1234567890123','Q243|Q42','Q243 foo','Q243\nQ42','https://www.wikidata.org/wiki/Q243',null])assert.equal(validExactQid(q),false);
});
