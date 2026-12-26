import test from 'node:test';
import assert from 'node:assert/strict';
import {referenceLink,safeReference} from '../web/youtube.mjs';
test('fallback query is encoded on fixed YouTube host',()=>{
 const u=new URL(referenceLink('rain & https://malicious.invalid/x'));
 assert.equal(u.hostname,'www.youtube.com');assert.equal(u.pathname,'/results');
 assert.equal(u.searchParams.get('search_query'),'rain & https://malicious.invalid/x');
});
test('only strict IDs and exact watch destination are allowed',()=>{
 const base={video_id:'abc123_-XYZ',title:'<b>title</b>',channel:'Test',url:'https://www.youtube.com/watch?v=abc123_-XYZ'};
 assert.deepEqual(safeReference(base),{url:base.url,title:base.title,channel:base.channel});
 for(const bad of [{video_id:'a?x=1'},{url:'javascript:alert(1)'},{url:base.url+'&x=1'},{url:'https://evil.invalid/'},{title:''},{channel:null}])assert.equal(safeReference({...base,...bad}),null);
});
