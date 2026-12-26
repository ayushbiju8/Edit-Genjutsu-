import {test} from 'node:test';
import assert from 'node:assert/strict';
import {buildSkillImport,validateSkillSelection,rankSkills} from '../web/skills.mjs';
const file=(name,content,path='')=>({name,size:new TextEncoder().encode(content).length,webkitRelativePath:path,text:async()=>content});
test('single markdown and folder reference import never includes script/asset bytes',async()=>{
 assert.deepEqual(await buildSkillImport([file('SKILL.md','hello')]),{markdown:'hello',files:[],authorized:true});
 const result=await buildSkillImport([file('SKILL.md','hello','skill/SKILL.md'),file('notes.md','reference','skill/references/notes.md'),{name:'run.py',size:12,webkitRelativePath:'skill/scripts/run.py',text:()=>{throw Error('must not read executable')}}],true);
 assert.deepEqual(result,{markdown:'hello',files:[{path:'references/notes.md',text:'reference'},{path:'scripts/run.py',bytes:12}],authorized:true});
});
test('invalid local paths, folders and oversized text fail before upload',async()=>{
 await assert.rejects(buildSkillImport([file('wrong.md','x')]),/SKILL/);
 await assert.rejects(buildSkillImport([file('SKILL.md','x','skill/SKILL.md'),file('x.md','x','skill/../x.md')],true),/path/);
 await assert.rejects(buildSkillImport([file('SKILL.md','x','skill/SKILL.md'),file('X.md','x','skill/References/X.md'),file('x.md','x','skill/references/x.md')],true),/duplicate/);
 await assert.rejects(buildSkillImport([file('SKILL.md','x'.repeat(65537))]),/64 KiB/);
});
test('external skill selection requires consent and exact snapshots, local never silently ignores',()=>{
 const a={id:'skill-a',revision:1,hash:'abc',markdown:'never included'},b={id:'skill-b',revision:2,hash:'def'};
 assert.deepEqual(validateSkillSelection([], 'local', false),{});
 assert.throws(()=>validateSkillSelection([a],'local',true),/FreeLLMAPI/);
 assert.throws(()=>validateSkillSelection([a],'freellm',false),/Approve sharing/);
 assert.throws(()=>validateSkillSelection([a,a],'freellm',true),/distinct/);
 assert.throws(()=>validateSkillSelection([a],'antigravity',true),/FreeLLMAPI/);
 assert.deepEqual(validateSkillSelection([a,b],'freellm',true),{skill_selections:[{id:'skill-a',revision:1,hash:'abc'},{id:'skill-b',revision:2,hash:'def'}],share_skills:true});
});

test('local metadata suggestions rank matching terms, never select a skill',()=>{
 const a={name:'generic-export',description:'Export settings'},b={name:'birthday-captions',description:'Birthday party caption typography'};
 const ranked=rankSkills([a,b],'Make a birthday video with caption typography');
 assert.equal(ranked[0].skill,b);assert.equal(ranked[0].matches,3);assert.equal(ranked[1].matches,0);
 assert.deepEqual(rankSkills([a,b],'video edit').map(x=>x.skill),[a,b]);
});
