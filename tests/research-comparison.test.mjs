import test from 'node:test';
import assert from 'node:assert/strict';
import {exactComparisonIds,safeComparisonSource,validateComparisonReview,approveResearchComparison,reviewedResearchComparisonPayload} from '../web/research-comparison.mjs';
const ids=['Q243','Q42'],ctx={projectId:'project',revision:2};
const row=(entity_id,value,hundredths)=>({source:{entity_id,label:'Fixture '+entity_id,entity_revision:42,facts:[{property_id:'P2048',value,unit:'m',statement_id:entity_id+'$12345678-abcd'}]},hundredths});
const result={project_id:ctx.projectId,revision:ctx.revision,review_id:'opaque',disclosure:'Reviewed Wikidata entries · not independently verified',comparisons:[{property_id:'P2048',metric:'Height',unit:'m',rows:[row(ids[0],'12.30',1230),row(ids[1],'0.000',0)]}]};
test('strict QIDs and fixed entity source links',()=>{
 assert.deepEqual(exactComparisonIds([' Q243 ','Q42']),ids);
 for(const i of [['Q1'],['Q1','Q1'],['q1','Q2'],['Q01','Q2'],['Q1','Q2','Q3','Q4','Q5'],['topic','Q2']])assert.throws(()=>exactComparisonIds(i));
 assert.equal(safeComparisonSource('Q243'),'https://www.wikidata.org/wiki/Q243');assert.equal(safeComparisonSource('Q1/evil'),null);
});
test('response validates exact QIDs, same property/unit, source revision and exact hundredths',()=>{
 assert.equal(validateComparisonReview(result,ids,ctx),result);
 for(const f of [r=>r.comparisons[0].rows[1].source.entity_id='Q666',r=>r.comparisons[0].rows[1].source.entity_id='Q243',r=>r.comparisons[0].rows[1].source.facts[0].value='0.001',r=>r.comparisons[0].rows[1].source.facts[0].unit='cm',r=>r.comparisons[0].rows[1].source.entity_revision=0,r=>r.comparisons[0].rows[0].hundredths=1231,r=>r.revision=3]){const r=structuredClone(result);f(r);assert.throws(()=>validateComparisonReview(r,ids,ctx))}
});
test('generation sends only server IDs and exact reviewed snapshot',()=>{
 const a=approveResearchComparison(result,'P2048',ids,ctx);
 assert.deepEqual(reviewedResearchComparisonPayload(result,'P2048',ids,a,ctx),{research_comparison_review_id:'opaque',research_comparison_property_id:'P2048',research_comparison_confirmed:true,research_comparison_project_id:'project',research_comparison_revision:2});
 for(const [r,p,i,c] of [[result,'P2049',ids,ctx],[result,'P2048',ids,{...ctx,revision:3}],[result,'P2048',[...ids].reverse(),ctx],[{...result,disclosure:'changed'},'P2048',ids,ctx]])assert.throws(()=>reviewedResearchComparisonPayload(r,p,i,a,c));
 assert.throws(()=>reviewedResearchComparisonPayload(result,'P2048',ids,null,ctx));
});
