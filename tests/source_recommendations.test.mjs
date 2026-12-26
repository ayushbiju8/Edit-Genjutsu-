import test from 'node:test';
import assert from 'node:assert/strict';
import {selectedSourceDefaults} from '../web/sources.mjs';
const candidates=['a','b','c','d','e'].map(id=>({id}));
test('Commons auto/review defaults use only actual recommended opaque IDs in ranked order',()=>{
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['d','b','e']},'sources'),['d','b','e']);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['bad','d','d',null,'c','a','b']},'sources'),['d','c','a']);
 assert.deepEqual(selectedSourceDefaults({candidates},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:'d'},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:[]},'sources'),[]);
 assert.deepEqual(selectedSourceDefaults(null,'sources'),[]);
});
test('Pexels keeps the existing upstream first-three default',()=>{
 assert.deepEqual(selectedSourceDefaults({candidates,recommended_ids:['d','e']},'stock-video'),['a','b','c']);
});
