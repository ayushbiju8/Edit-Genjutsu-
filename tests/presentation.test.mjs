import test from 'node:test';
import assert from 'node:assert/strict';
import {presentationMode,presentationLayout,mediaGeometry} from '../web/presentation.mjs';
import {fitRect} from '../web/effects.mjs';

const legacy={titleX:540,titleY:405,align:'center',size:125,lines:3,width:850,mediaY:1060,mediaScale:1,graphicY:1450,captionY:1610};
test('legacy returns exact object and source transform',()=>{
 assert.equal(presentationLayout({},legacy),legacy);
 assert.equal(presentationLayout({presentation:'legacy'},legacy),legacy);
 assert.equal(presentationMode({presentation:'unknown'}),'legacy');
 assert.deepEqual(mediaGeometry(legacy),{x:540,y:1060,width:746,height:600,scale:1,tilt:-.035,frame:true,anchorX:215,anchorY:-35});
});
test('cinema and clean use exact full-height geometry, no accidental tilt or border',()=>{
 for(const mode of ['cinema','clean']){
  const spec=presentationLayout({presentation:mode,layout:'poster'},legacy);
  assert.equal(spec.showTitle,mode==='cinema');assert.equal(spec.fullBleed,true);
  assert.equal(spec.titleX,90);assert.equal(spec.shade,'bottom');
  assert.deepEqual(mediaGeometry(spec),{x:540,y:960,width:1080,height:1920,scale:1,tilt:0,frame:false,anchorX:0,anchorY:0});
 }
 const hero=presentationLayout({presentation:'cinema',layout:'hero'},legacy);
 assert.equal(hero.shade,'top');assert.equal(hero.titleY,285);
});
test('full-bleed cover crops symmetrically, contain preserves original',()=>{
 assert.deepEqual(fitRect(800,400,'cover',1080,1920),[-1920,-960,3840,1920]);
 assert.deepEqual(fitRect(800,400,'contain',1080,1920),[-540,-270,1080,540]);
 assert.deepEqual(fitRect(270,480,'cover',1080,1920),[-540,-960,1080,1920]);
});
