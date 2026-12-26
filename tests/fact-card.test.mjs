import test from 'node:test';
import assert from 'node:assert/strict';
import {factCardStyle,factCardText,drawFactCard,factCardAnchor} from '../web/fact-card.mjs';
const c={track:'Graphics',style:'fact_card',text:'Population\n13,400,000 people\nWikidata · Q312',start:2,duration:3,motion:'none',color:'#129ba6'};
const contexts=()=>{
 const log=[],fn=(name)=>(...args)=>log.push([name,...args]);
 const ctx=Object.fromEntries(['save','restore','translate','rotate','scale','beginPath','roundRect','fillRect','fill','stroke','fillText'].map(k=>[k,fn(k)]));
 ctx.createLinearGradient=()=>({addColorStop(){}});
 ctx.measureText=x=>({width:Array.from(x).length*parseFloat(ctx.font.split(' ')[1])*.56});
 return{ctx,log};
};
test('edit contract, exact value and source, fit in both aspect ratios',()=>{
 assert(factCardStyle(c));assert(!factCardStyle({...c,track:'Scenes'}));
 assert.deepEqual(factCardText(c.text.replaceAll('\n','\r\n')),{label:'Population',value:'13,400,000 people',source:'Wikidata · Q312'});
 for(const spec of [{canvasW:1080,canvasH:1920},{canvasW:1920,canvasH:1080}]){
  const {ctx,log}=contexts();drawFactCard(ctx,c,3,30,spec);
  assert.deepEqual(log.filter(a=>a[0]==='fillText').map(a=>a[1]),['Population','13,400,000 people','Wikidata · Q312']);
  const anchor=factCardAnchor(c,3,30,spec);assert(anchor.x>0&&anchor.x<1&&anchor.y>0&&anchor.y<1);
  assert.equal(factCardAnchor(c,2,30,spec),null);
  const long='REPRODUCIBLE'.repeat(40);
  const q=contexts();drawFactCard(q.ctx,{...c,text:'Label\n'+long+'\nCredit'},3,30,spec);
  assert.equal(q.log.filter(a=>a[0]==='fillText').slice(1,-1).map(a=>a[1]).join(''),long);
 }
});
test('deterministic staggered entrance and clip motion transforms',()=>{
 const p={canvasW:1080,canvasH:1920};
 const logs=(t,c1=c)=>{const {ctx,log}=contexts();drawFactCard(ctx,c1,t,30,p);return log};
 assert.deepEqual(logs(2),[]);
 assert.deepEqual(logs(2.1),logs(2.1));
 assert.notDeepEqual(logs(2.1),logs(2.3));
 assert.deepEqual(logs(3),logs(4));
 assert(logs(3,{...c,scale:1.3}).some(a=>a[0]==='scale'&&a[1]===1.3));
});
