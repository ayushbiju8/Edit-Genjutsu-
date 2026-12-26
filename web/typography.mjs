// Native, seekable text engine. No clock, external fonts, markup or executable input.
export const DEFAULT_TYPOGRAPHY=Object.freeze({font:'sans',size:88,weight:800,align:'center',color:'#f7f7f2',plate:true,plate_color:'#171623',stroke:0,shadow:false,max_lines:3,enter:'rise',enter_frames:9,exit:'fade',exit_frames:5,stagger:2});
// A small original, install-free set of editable design directions. The
// selection is a starting point, not a separate renderer or immutable template.
export const TYPOGRAPHY_PRESETS=Object.freeze({
 editorial:{...DEFAULT_TYPOGRAPHY,size:110,weight:900,align:'left',color:'#fff5dd',plate_color:'#252233',max_lines:3,enter:'rise',enter_frames:11,exit:'fade',exit_frames:6,stagger:3},
 cinema:{...DEFAULT_TYPOGRAPHY,font:'serif',size:104,weight:700,align:'center',color:'#fff2d2',plate_color:'#111923',enter:'fade',enter_frames:14,exit:'fade',exit_frames:9,stagger:2},
 technical:{...DEFAULT_TYPOGRAPHY,font:'mono',size:76,weight:600,align:'left',color:'#c9f6db',plate_color:'#182729',max_lines:4,enter:'pop',enter_frames:7,exit:'fade',exit_frames:4,stagger:2},
 callout:{...DEFAULT_TYPOGRAPHY,size:48,weight:800,align:'center',color:'#172828',plate_color:'#cfe98f',max_lines:2,enter:'pop',enter_frames:6,exit:'fade',exit_frames:4,stagger:0},
 caption:{...DEFAULT_TYPOGRAPHY,size:48,weight:700,color:'#ffffff',plate_color:'#111111',max_lines:2,enter:'none',enter_frames:0,exit:'none',exit_frames:0,stagger:0},
});
// Named installed families remove per-profile generic-font preferences from
// the normal Linux path; fallbacks are explicit and no fonts are bundled.
const families={sans:'"DejaVu Sans", "Liberation Sans", Arial, sans-serif',serif:'"DejaVu Serif", "Liberation Serif", Georgia, serif',mono:'"DejaVu Sans Mono", "Liberation Mono", "Courier New", monospace'};
const font=(s,n)=>`${s.weight} ${n}px ${families[s.font]||families.sans}`;
const clamp=(n,a,b)=>Math.min(b,Math.max(a,n));
const ease=n=>1-(1-n)**3;
const segmenter=typeof Intl.Segmenter==='function'?new Intl.Segmenter(undefined,{granularity:'grapheme'}):null;
const graphemes=s=>segmenter?Array.from(segmenter.segment(s),v=>v.segment):Array.from(s);
// Preserve all non-whitespace graphemes, wrapping at words or, only when needed,
// grapheme boundaries. Explicit line breaks are honored.
export function wrapText(text,maxWidth,measure){
 const lines=[];
 for(const paragraph of String(text).split(/\r?\n/)){
  let line='';
  for(const word of paragraph.trim().split(/\s+/u).filter(Boolean)){
   if(line&&measure(line+' '+word)<=maxWidth){line+=' '+word;continue}
   if(line){lines.push(line);line=''}
   if(measure(word)<=maxWidth){line=word;continue}
   for(const glyph of graphemes(word)){
    if(line&&measure(line+glyph)>maxWidth){lines.push(line);line=''}
    line+=glyph;
   }
  }
  lines.push(line);
 }
 return lines;
}
export function textBox(track,spec){
 if(track==='Scenes')return {width:spec.width,height:Math.min(330, spec.lines*spec.size*1.1),top:-spec.size*.88};
 if(track==='Graphics')return {width:860,height:172,top:-95};
 return spec.canvasH?{width:1500,height:142,top:-66}:{width:900,height:Math.max(92,1680-spec.captionY+70),top:-70};
}
const layoutCache=new Map();
let measurementContext=null;
function canonicalMeter(ctx){
 if(!ctx.canvas||typeof document==='undefined')return ctx;
 if(!measurementContext){const surface=document.createElement('canvas');surface.width=surface.height=1;measurementContext=surface.getContext('2d')}
 return measurementContext||ctx;
}
export function contrastRatio(a,b){
 const luminance=h=>{const n=[1,3,5].map(i=>parseInt(h.slice(i,i+2),16)/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);return .2126*n[0]+.7152*n[1]+.0722*n[2]};
 const x=luminance(a),y=luminance(b);return (Math.max(x,y)+.05)/(Math.min(x,y)+.05);
}
export function fitTypography(ctx,text,style,box){
 const meter=canonicalMeter(ctx),s={...DEFAULT_TYPOGRAPHY,...style},key=JSON.stringify([text,s.font,s.weight,s.size,s.max_lines,s.stroke,s.shadow,s.plate,s.plate_color,s.color,box.width,box.height]);
 if(layoutCache.has(key)){const v=layoutCache.get(key);layoutCache.delete(key);layoutCache.set(key,v);return v}
 const padding=s.plate?Math.min(22,Math.max(12,Math.floor(box.height*.12))):12, maxW=Math.max(1,box.width-2*padding), maxH=Math.max(1,box.height-2*padding);
 // Actual glyph ink bounds can exceed advance width (italic, diacritics).
 let result;
 function attempt(size){
  meter.font=font(s,size);meter.textAlign='left';meter.textBaseline='alphabetic';
  const metric=str=>meter.measureText(str), measure=str=>{const m=metric(str);return Math.max(m.width,Math.max(0,m.actualBoundingBoxLeft||0)+Math.max(0,m.actualBoundingBoxRight||0))};
  const lines=wrapText(text,maxW,measure);
  const glyphs=lines.map(line=>{const m=metric(line);return {line,width:measure(line),ascent:m.actualBoundingBoxAscent||0,descent:m.actualBoundingBoxDescent||0,left:m.actualBoundingBoxLeft||0}});
  const ascent=Math.max(size*.8,...glyphs.map(g=>g.ascent)),descent=Math.max(size*.2,...glyphs.map(g=>g.descent));
  const dy=Math.max(size*1.18,ascent+descent+(s.plate?14:size*.08)), total=ascent+descent+dy*(lines.length-1);
  return {size,lines:glyphs,ascent,descent,dy,total,padding,widest:Math.max(0,...glyphs.map(g=>g.width)),fits:total<=maxH&&glyphs.every(g=>g.width<=maxW+.01)};
 }
 // Use quantized integer pixel sizes; if necessary, relax the requested line
 // limit before reducing below legibility. No ellipses or discarded lines.
 for(let n=s.size;n>=28;n-=2){const a=attempt(n);if(a.fits&&a.lines.length<=s.max_lines){result=a;break}}
 if(!result)for(let n=s.size;n>=1;n--){const a=attempt(n);if(a.fits){result=a;break}}
 result??=attempt(1);
 const warnings=[];
 if(s.plate&&contrastRatio(s.color,s.plate_color)<4.5)warnings.push('Low text / backdrop contrast; choose higher contrast colors.');
 if(result.size<28)warnings.push('Text below 28 px; export blocked until you split or shorten the clip.');
 if(result.lines.length>s.max_lines)warnings.push('Requested line count exceeded; all text retained.');
 if(!result.fits)warnings.push('Text exceeds its available box; split or shorten the clip.');
 result={...result,warnings};
 layoutCache.set(key,result);if(layoutCache.size>128)layoutCache.delete(layoutCache.keys().next().value);
 return result;
}
// Allocate at most half the clip to entrance, a quarter to exit; every line
// receives a visible hold, even for very short clips. No word timestamps are
// inferred from these purely decorative line movements.
export function lineMotion(style,frame,total,line,count,primaryHardCut=false){
 const s={...DEFAULT_TYPOGRAPHY,...style};total=Math.max(1,total);frame=clamp(frame,0,total-1);
 const stagger=s.enter==='none'||count<2?0:Math.min(s.stagger,Math.floor(Math.max(0,Math.floor(total/2)-1)/(count-1)));
 const delay=line*stagger, enter=s.enter==='none'?0:Math.min(s.enter_frames,Math.max(0,Math.floor(total/2)-stagger*(count-1)));
 const exit=s.exit==='none'?0:Math.min(s.exit_frames,Math.floor(total/4));
 const progress=enter?ease(clamp((frame-delay)/enter,0,1)):1;
 const end=exit?ease(clamp((total-1-frame)/exit,0,1)):1;
 // The primary headline starts visibly at a hard scene cut. Explicit dip
 // transitions still keep their original fade behavior.
 const alpha=(primaryHardCut&&line===0?Math.max(.30,progress):progress)*end;
 return {alpha,y:(s.enter==='rise'?(1-progress)*34:0)+(s.exit==='rise'?(end-1)*26:0),scale:s.enter==='pop'?.84+.16*progress:1};
}
export function drawTypography(ctx,c,t,fps,spec,localX=0,localY=0,strict=false){
 const s={...DEFAULT_TYPOGRAPHY,...c.typography},box=textBox(c.track,spec);
 ctx.save();
 const layout=fitTypography(ctx,c.text,s,box);
 if(strict&&(!layout.fits||layout.size<28)){ctx.restore();throw Error('Typography too small or overflowing: split or shorten the '+c.track+' clip before export (minimum 28 px).')}
 const frame=Math.round((t-c.start)*fps), total=Math.max(1,Math.round(c.duration*fps));
 const baseline=box.top+layout.padding+layout.ascent;
 ctx.font=font(s,layout.size);ctx.textBaseline='alphabetic';ctx.textAlign='left';
 const parentAlpha=ctx.globalAlpha;
 for(const [index,g] of layout.lines.entries()){
  const m=lineMotion(s,frame,total,index,layout.lines.length,c.track==='Scenes'&&(!c.transition||c.transition.kind==='cut'));
  const x=s.align==='center'?-g.width/2:s.align==='left'?-box.width/2+layout.padding:box.width/2-layout.padding-g.width;
  // Poster titles anchor at their left boundary; the entire box is translated
  // right from the legacy title origin before the line alignment.
  const offset=c.track==='Scenes'&&spec.align==='left'?box.width/2:0;
  const y=baseline+index*layout.dy;
  ctx.save();ctx.translate(localX+offset+x+g.width/2,localY+y+m.y);ctx.scale(m.scale,m.scale);ctx.globalAlpha=parentAlpha*m.alpha;
  const inkX=-g.width/2+Math.max(0,g.left);
  if(s.plate){ctx.fillStyle=s.plate_color;ctx.beginPath();ctx.roundRect(-g.width/2-15,-layout.ascent-7,g.width+30,layout.ascent+layout.descent+14,10);ctx.fill()}
  if(s.shadow){ctx.shadowColor='#000';ctx.shadowBlur=4;ctx.shadowOffsetY=3}
  if(s.stroke){ctx.strokeStyle=s.plate_color;ctx.lineWidth=s.stroke*2;ctx.lineJoin='round';ctx.strokeText(g.line,inkX,0)}
  ctx.fillStyle=s.color;ctx.fillText(g.line,inkX,0);ctx.restore();
 }
 ctx.restore();return layout;
}
const $=id=>document.getElementById(id);
const controls=['font','size','weight','align','color','plate','plate_color','stroke','shadow','max_lines','enter','enter_frames','exit','exit_frames','stagger'];
const nums=['size','weight','stroke','max_lines','enter_frames','exit_frames','stagger'];
const bools=['plate','shadow'];
const labelNames={font:'Font',size:'Text size',weight:'Weight',align:'Alignment',color:'Text color',plate:'Solid backdrop',plate_color:'Backdrop / outline color',stroke:'Outline width',shadow:'Shadow',max_lines:'Preferred lines',enter:'Entrance',enter_frames:'Entrance frames',exit:'Exit',exit_frames:'Exit frames',stagger:'Line stagger (frames)'};
function field(panel,name,el){const l=document.createElement('label');l.textContent=name;l.append(el);panel.append(l)}
export function installTypographyInspector(){
 const panel=document.createElement('details');panel.id='typographyPanel';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Kinetic typography';panel.append(summary);
 const enable=document.createElement('input');enable.id='typeEnabled';enable.type='checkbox';field(panel,'Custom typography',enable);
 const body=document.createElement('div');body.id='typeControls';panel.append(body);
 const preset=document.createElement('select');preset.id='typePreset';
 for(const [v,name] of [['','Custom values'],['editorial','Bold editorial'],['cinema','Cinema serif'],['technical','Technical mono'],['callout','Accent callout'],['caption','Readable caption (no animation)']])preset.append(new Option(name,v));field(body,'Style starting point',preset);
 for(const key of controls){
  let el;
  const options={font:['sans','serif','mono'],weight:[400,500,600,700,800,900],align:['left','center','right'],enter:['none','fade','rise','pop'],exit:['none','fade','rise']}[key];
  if(options){el=document.createElement('select');for(const v of options)el.append(new Option(v,v))}
  else{el=document.createElement('input');el.type=bools.includes(key)?'checkbox':nums.includes(key)?'number':'color';const range={size:[28,160],stroke:[0,6],max_lines:[1,6],enter_frames:[0,60],exit_frames:[0,60],stagger:[0,8]}[key];if(range){el.min=range[0];el.max=range[1];el.step=1}}
  el.id='type_'+key;field(body,labelNames[key],el);
 }
 const hint=document.createElement('small');hint.className='effect-help';hint.id='typeWarning';hint.textContent='Animation is clip-relative, not speech timing. Apply to commit.';body.append(hint);
 enable.onchange=()=>{body.hidden=!enable.checked};
 preset.onchange=()=>{const s=TYPOGRAPHY_PRESETS[preset.value];if(!s)return;for(const k of controls){const el=$('type_'+k);if(bools.includes(k))el.checked=s[k];else el.value=s[k]}};
 $('clipColor').parentElement.after(panel);
 for(const k of controls)$('type_'+k).addEventListener('input',()=>{preset.value=''});
}
export function syncTypographyInspector(c,locked,spec){
 const panel=$('typographyPanel');if(!panel)return;
 panel.hidden=!c||!!c.graphic||!['Scenes','Graphics','Captions'].includes(c.track);if(panel.hidden)return;
 const s={...DEFAULT_TYPOGRAPHY,...c.typography};$('typeEnabled').checked=!!c.typography;$('typeEnabled').disabled=locked;$('typeControls').hidden=!c.typography;
 for(const k of controls){const el=$('type_'+k);el.disabled=locked;if(bools.includes(k))el.checked=s[k];else el.value=s[k]}
 $('typePreset').disabled=locked;$('typePreset').value=Object.keys(TYPOGRAPHY_PRESETS).find(name=>controls.every(k=>TYPOGRAPHY_PRESETS[name][k]===s[k]))||'';
 if(c.typography&&spec){
  const ctx=document.createElement('canvas').getContext('2d');
  const result=fitTypography(ctx,c.text,s,textBox(c.track,spec));
  $('typeWarning').textContent=[...result.warnings,'Animation is clip-relative, not speech timing. Apply to commit.'].join(' ');
 }
}
export function readTypography(){
 if(!$('typeEnabled').checked)return null;
 const s={};
 for(const k of controls){const el=$('type_'+k);s[k]=bools.includes(k)?el.checked:nums.includes(k)?Number(el.value):el.value;if(nums.includes(k)&&(!Number.isInteger(s[k])||el.value===''))throw Error('Typography requires integer values.')}
 return s;
}
