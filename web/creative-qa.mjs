// Read-only local diagnostics from the exact exported project snapshot and
// sampled decoded MP4. These are not an aesthetic score or correctness gate.
let panel;
function node(tag,text,className){const e=document.createElement(tag);e.textContent=text;if(className)e.className=className;return e}
function metric(list,label,value){if(value===null||value===undefined)return;const row=node('div','');row.append(node('span',label),node('strong',String(value)));list.append(row)}
function format(n,unit=''){return Number.isFinite(n)?`${n.toFixed(1)}${unit}`:null}
export function showCreativeReview(result){
 if(!result){if(panel){panel.hidden=true;panel.replaceChildren()}return}
 const review=result.creative_review, decoded=result.quality, audio=result.audio_quality;
 if(!review&&!decoded&&!audio)return;
 if(!panel){panel=document.createElement('details');panel.id='creativeReview';document.querySelector('#exportBox').append(panel)}
 panel.replaceChildren();panel.hidden=false;panel.open=false;
 const adv=Array.isArray(review?.advisories)?review.advisories:[];
 const dec=Array.isArray(result.decoded_advisories)?result.decoded_advisories:[];
 const sound=Array.isArray(result.audio_advisories)?result.audio_advisories:[];
 panel.append(node('summary',`Creative review · ${adv.length+dec.length+sound.length} suggestions`));
 const body=node('div','','creative-review-body'),rows=node('div','','creative-review-metrics');
 body.append(node('p','Descriptive editing metrics, not an aesthetic score or a validation failure. Source metrics are scheduled layers; decoded motion uses 2 samples/sec.','creative-review-note'));
 if(review?.status==='measured'){
  const m=review.metrics||{};
  metric(rows,'Scene changes',m.scene_changes);
  metric(rows,'Scene layouts / visual signatures',`${m.distinct_midpoint_compositions}/${m.scene_midpoints} midpoint samples`);
  metric(rows,'Distinct imported base sources',m.distinct_base_imports);
  metric(rows,'Dominant base still',format(m.dominant_base_still_pct,'%'));
  metric(rows,'Longest unanimated base still',format(m.longest_unanimated_base_still_hold_seconds,'s'));
  metric(rows,'Scheduled base video',format(m.scheduled_base_video_pct,'%'));
  metric(rows,'Scheduled video on any layer',format(m.scheduled_any_video_pct,'%'));
  metric(rows,'Authored caption clips',m.caption_clips);
 }else if(review?.reason){body.append(node('p',review.reason,'creative-review-note'))}
 if(decoded?.status==='sampled'&&decoded.motion){
  metric(rows,'Decoded median gray change',format(decoded.motion.median_change_gray_255,'/255'));
  metric(rows,'Longest sampled low-change span',format(decoded.motion.longest_low_change_span_seconds,'s'));
  metric(rows,'Near-black samples near planned dips',decoded.motion.near_black_samples_near_planned_black_dips);
  metric(rows,'Near-black samples outside dips',decoded.motion.near_black_samples_outside_planned_black_dips);
 }else if(decoded?.reason){body.append(node('p',decoded.reason,'creative-review-note'))}
 if(audio?.status==='measured'){
  metric(rows,'Decoded audio duration',format(audio.decoded_duration_seconds,'s'));
  metric(rows,'Audio duration difference',format(audio.duration_delta_seconds,'s'));
  metric(rows,'Decoded audio sample peak',audio.sample_peak_dbfs==null?'Silence':format(audio.sample_peak_dbfs,' dBFS'));
  metric(rows,'Active audio windows',`${audio.active_windows}/${audio.measured_windows} (250ms)`);
  metric(rows,'Near-silent audio windows',`${audio.near_silent_windows} (≤ -50 dBFS RMS)`);
  metric(rows,'Samples at/above full scale',audio.at_or_above_full_scale_samples);
  body.append(node('p','Decoded audio metrics use native sample-rate/channel PCM. Sample peak is not true peak or LUFS; quiet windows may be intentional.','creative-review-note'));
 }else if(audio?.status==='no_audio_stream'){
  metric(rows,'Decoded audio',audio.scheduled_audible_audio?'No stream despite scheduled audio':'No stream · no audible audio scheduled');
 }else if(audio?.reason){body.append(node('p','Audio audit unavailable: '+audio.reason,'creative-review-note'))}
 body.append(rows);
 if(adv.length||dec.length||sound.length){
  const ul=node('ul','');
  for(const a of adv){if(typeof a?.message==='string')ul.append(node('li',a.message))}
  for(const a of [...dec,...sound]){if(typeof a==='string')ul.append(node('li',a))}
  body.append(ul);
 }else body.append(node('p','No configured advisory threshold was crossed. Review the actual video for creative quality.','creative-review-note'));
 panel.append(body)
}
