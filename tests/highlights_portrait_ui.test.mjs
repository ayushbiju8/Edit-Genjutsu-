import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';

// app.js boots the entire application on import. Exercise the actual two
// small control functions in isolation with only a minimal document stub,
// and verify their production callers and markup. No app/browser/network.
const app=readFileSync(new URL('../web/app.js',import.meta.url),'utf8');
const html=readFileSync(new URL('../web/index.html',import.meta.url),'utf8');
const from=app.indexOf('function syncHighlightsPortrait(');
const to=app.indexOf('function acceptProjectSnapshot(',from);
assert.ok(from>=0&&to>from);
function harness(){
 const els={
  highlightsPortrait:{checked:false,disabled:true},
  highlightsPortraitRow:{hidden:true},
  provider:{value:'local'},localDesign:{value:'classic'}
 };
 const sandbox={project:{},running:false,saving:false,exporting:false,$:id=>els[id]};
 vm.createContext(sandbox);
 vm.runInContext(app.slice(from,to),sandbox);
 return{els,sandbox,sync:(...args)=>sandbox.syncHighlightsPortrait(...args),
  payload:(...args)=>({...sandbox.highlightsPortraitPayload(...args)})};
}
test('Portrait Highlights control is explicitly unchecked, disabled/hidden by default and described',()=>{
 const checkbox=html.match(/<input[^>]*id="highlightsPortrait"[^>]*>/)?.[0];
 assert.ok(checkbox);assert.match(checkbox,/type="checkbox"/);assert.match(checkbox,/\bdisabled\b/);
 assert.doesNotMatch(checkbox,/\bchecked(?:\s|=|>|\/)/);
 assert.match(html,/<div id="highlightsPortraitRow" hidden>/);
 assert.match(html,/Portrait short \(9:16\) · subject-safe framing/);
 assert.match(html,/Selects original highlights for a vertical edit; uncertain crops keep full source\. No reference is required\./);
});
test('Portrait Highlights visibility and opt-in reset are local explicit mode only',()=>{
 const {els,sandbox,sync}=harness(),control=els.highlightsPortrait,row=els.highlightsPortraitRow;
 sync();assert.equal(row.hidden,true);assert.equal(control.disabled,true);
 els.localDesign.value='highlights';sync();assert.equal(row.hidden,false);assert.equal(control.disabled,false);assert.equal(control.checked,false);
 control.checked=true;sync();assert.equal(control.checked,true); // ordinary refresh/revision
 for(const busy of ['running','saving','exporting']){
  sandbox[busy]=true;sync();assert.equal(control.disabled,true);assert.equal(control.checked,true);
  sandbox[busy]=false;sync();assert.equal(control.disabled,false);
 }
 sync(false,true);assert.equal(control.disabled,true);sync(false,false);assert.equal(control.disabled,false);
 sync(true);assert.equal(control.checked,false); // initial/project switch/reset
 control.checked=true;els.provider.value='freellm';sync();assert.equal(row.hidden,true);assert.equal(control.checked,false);assert.equal(control.disabled,true);
 els.provider.value='local';sync();assert.equal(control.checked,false);
 control.checked=true;els.localDesign.value='reference_edit';sync();assert.equal(row.hidden,true);assert.equal(control.checked,false);
 els.localDesign.value='highlights';sync();assert.equal(control.checked,false);
 sandbox.project=null;control.checked=true;sync();assert.equal(row.hidden,true);assert.equal(control.checked,false);
});
test('Portrait Highlights flag only on an explicit local Highlights generation, not Classic, external, reference or stock scopes',()=>{
 const {payload}=harness();
 assert.deepEqual(payload('local','highlights',true),{highlights_portrait:true});
 for(const args of [
  ['local','highlights'],['local','highlights',false],['local','highlights',1],['local','classic',true],
  ['local','reference_edit',true],['local','editorial',true],['freellm','highlights',true],
  ['antigravity','highlights',true],['local','highlights',true,['asset']],['local','highlights',true,[]]
 ])assert.deepEqual(payload(...args),{},JSON.stringify(args));
 // Actual Generate consumes the same opt-in helper; source/ref options
 // remain independent. Provider/design/project changes clear the opt-in.
 assert.match(app,/const portraitOptions=highlightsPortraitPayload\(common\.provider,common\.local_design,\$\('highlightsPortrait'\)\.checked&&!\$\('highlightsPortrait'\)\.disabled,visualAssetIds\)/);
 assert.match(app,/\.\.\.sourceArcOptions,\.\.\.portraitOptions,/);
 assert.match(app,/syncHighlightsPortrait\(switched\|\|first\|\|s\.reset\)/);
 assert.match(app,/syncHighlightsPortrait\(false,running\|\|exporting\|\|saving\|\|heavy\)/);
 assert.match(app,/\$\('provider'\)\.addEventListener\('change',[^\n]+syncHighlightsPortrait\(true\)/);
 assert.match(app,/\$\('localDesign'\)\.addEventListener\('change',[^\n]+syncHighlightsPortrait\(true\)/);
});
