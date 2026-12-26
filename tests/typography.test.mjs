import test from 'node:test';
import assert from 'node:assert/strict';
import {wrapText,fitTypography,lineMotion,contrastRatio,DEFAULT_TYPOGRAPHY,TYPOGRAPHY_PRESETS} from '../web/typography.mjs';
const fakeCtx={font:'',measureText(s){let size=Number(this.font.match(/(\d+)px/)[1]),width=Array.from(s).length*size*.55;return{width,actualBoundingBoxLeft:0,actualBoundingBoxRight:width,actualBoundingBoxAscent:size*.78,actualBoundingBoxDescent:size*.22}}};
test('all graphemes retained; explicit newline and overlong word wrap',()=>{
 const s='Design with care\nAverylongword 🚀 e\u0301';let lines=wrapText(s,7,x=>Array.from(x).length);
 assert.equal(lines.join('').replace(/\s/gu,''),s.replace(/\s/gu,''));
 assert(lines.every(l=>Array.from(l).length<=7));
});
test('fit respects content and warns rather than truncates',()=>{
 const s='Every letter matters '.repeat(15),result=fitTypography(fakeCtx,s,{...DEFAULT_TYPOGRAPHY,max_lines:1},{width:440,height:120});
 assert.equal(result.lines.map(g=>g.line).join('').replace(/\s/gu,''),s.replace(/\s/gu,''));
 assert(result.warnings.some(v=>v.includes('line count')));
 assert(result.fits);
 assert.equal(contrastRatio('#ffffff','#000000'),21);
 const low=fitTypography(fakeCtx,'test',{...DEFAULT_TYPOGRAPHY,color:'#555555',plate_color:'#555555'},{width:440,height:120});
 assert(low.warnings.some(v=>v.includes('contrast')));
});
test('frame sampling is seek-deterministic and short clips stay visible',()=>{
 const s=DEFAULT_TYPOGRAPHY, frames=[0,3,7,12,25,29,12,0];
 const states=frames.map(f=>lineMotion(s,f,30,1,2));
 assert.deepEqual(states[3],states[6]);assert.deepEqual(states[0],states[7]);
 assert.equal(states[0].alpha,0);assert.equal(states[3].alpha,1);assert.equal(states[5].alpha,0);
 assert.equal(lineMotion(s,0,1,0,1).alpha,1);
 assert.equal(lineMotion(s,0,30,0,2,true).alpha,.30);
 assert.equal(lineMotion(s,0,30,1,2,true).alpha,0);
 assert.equal(lineMotion(s,29,30,0,2,true).alpha,0);
 assert.equal(lineMotion({...s,enter:'none',exit:'none'},0,30,0,1).alpha,1);
});

test('presets have high designed contrast and accessible caption timing',()=>{
 for(const style of Object.values(TYPOGRAPHY_PRESETS))assert(contrastRatio(style.color,style.plate_color)>=4.5);
 assert.equal(TYPOGRAPHY_PRESETS.caption.enter,'none');assert.equal(TYPOGRAPHY_PRESETS.caption.exit,'none');
});
