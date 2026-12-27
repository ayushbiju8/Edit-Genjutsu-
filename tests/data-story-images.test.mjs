import test from 'node:test';
import assert from 'node:assert/strict';
import {eligibleDataStoryImages,validateDataStoryImages,approveDataStoryImages,reviewedDataStoryImagesPayload} from '../web/data-story-images.mjs';
import {syntheticDataStory} from '../web/data-story.mjs';
const id=n=>String(n).padStart(32,'0');
const img=(n,extra={})=>({id:id(n),name:'Picture '+n,kind:'image',url:'/media/'+id(n)+'.jpg',...extra});
const s=syntheticDataStory(),c={projectId:'one',revision:3,assets:[img(1),img(2)]},m=[{row_index:1,asset_id:id(1)}];
test('only exact local image assets with valid provenance may be selected',()=>{
 const licensed=img(9,{source:{author:'Author',title:'Title',license:'CC BY 4.0',source_id:'commons:x',page:'https://commons.wikimedia.org/x',license_url:'https://creativecommons.org/licenses/by/4.0/'}});
 const bad=[img(3,{kind:'video'}),img(4,{url:'https://remote.example/x.jpg'}),img(5,{url:'//evil/media/x.jpg'}),img(6,{url:'/media/../x.jpg'}),img(7,{url:'/media/'+id(8)+'.jpg'}),img(10,{efhub_capture:{}}),img(11,{source:{author:'A'}}),img(12),img(12),img(13,{url:'/media/'+id(13)+'.svg'})];
 assert.deepEqual(eligibleDataStoryImages([...c.assets,licensed,...bad]).map(a=>a.id),[id(1),id(2),id(9)]);
});
test('explicit bounded mapping; exact snapshot approval, no auto use',()=>{
 const a=approveDataStoryImages(s,m,c);
 assert.deepEqual(reviewedDataStoryImagesPayload(s,[],null,c),{});
 assert.deepEqual(reviewedDataStoryImagesPayload(s,m,a,c),{data_story_images:m,data_story_images_confirmed:true});
 for(const x of [[{row_index:3,asset_id:id(1)}],[{row_index:1.1,asset_id:id(1)}],[{row_index:1,asset_id:id(1),url:'https://evil.example'}],[{row_index:1,asset_id:id(99)}],[...m,...m],[...m,{row_index:2,asset_id:id(1)}]])assert.throws(()=>validateDataStoryImages(s,x,c));
 for(const [story,mapping,context] of [[s,m,{...c,revision:4}],[s,m,{...c,projectId:'two'}],[{...s,title:'Other'},m,c],[{...s,rows:[...s.rows].reverse()},m,c],[s,[{row_index:0,asset_id:id(1)}],c],[s,m,{...c,assets:[img(1,{name:'Different'}),img(2)]}],[s,m,{...c,assets:[img(2)]}]])assert.throws(()=>reviewedDataStoryImagesPayload(story,mapping,a,context));
 assert.throws(()=>reviewedDataStoryImagesPayload(s,m,null,c));
});
