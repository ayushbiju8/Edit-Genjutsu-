// Original editable native motion cards. Rendering is deterministic at an
// exact frame; the same functions serve live Canvas and encoder capture.
import {motion,bezier,CURVES,clamp,frameContains} from './motion.mjs';
import {wrapText} from './typography.mjs';
const DESIGN_WIDTH=760, WIDTH=1080, HEIGHT=1920;
const COLORS={
 ink:{bg:'#15112b',surface:'#27203e',border:'#514768',ink:'#faf7ff',muted:'#c5bcd7',rail:'#39324d',shadow:'#080616'},
 paper:{bg:'#fbf4e7',surface:'#eee6d7',border:'#d0c5b5',ink:'#25203a',muted:'#514a62',rail:'#d9d0c3',shadow:'#473b50'}
};
const isPlain=s=>typeof s==='string'&&![...s].some(c=>/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(c));
const textOk=(s,max,required=false)=>isPlain(s)&&[...s].length<=max&&(!required||s.trim().length>0);
const valueOk=v=>Number.isFinite(v)&&v>=0&&v<=1e9&&Math.abs(Math.round(v*100)-v*100)<=.0001;
export const graphicHeight=g=>g.kind==='metric'?304:g.layout==='portrait_columns'?1180:150+g.items.length*64;
export function validateGraphic(g,title){
 if(!textOk(title,42,true))throw Error('Graphic title must be nonempty and at most 42 characters');
 if(!['metric','comparison'].includes(g.kind)||!Array.isArray(g.items)||(g.kind==='metric'?g.items.length!==1:g.items.length<2||g.items.length>4))throw Error('A metric needs one row; comparison needs two to four rows');
 const portrait=g.layout==='portrait_columns',layout=g.layout??'horizontal';
 if(!['horizontal','portrait_columns'].includes(layout)||(portrait&&g.kind!=='comparison')||!textOk(g.source??'',84)||(!portrait&&g.source))throw Error('Portrait columns require comparison; source text max 84 characters');
 const labels=new Set();
 for(const item of g.items){
  const key=item.label?.trim().toLowerCase();
  if(!textOk(item.label,20,true)||labels.has(key)||!valueOk(item.value)||(g.unit==='%'&&item.value>100))throw Error('Distinct labels; values 0–1 billion, max two decimals (percentages 0–100)');
  labels.add(key);
 }
 if(!textOk(g.subtitle,70)||!textOk(g.unit,12)||g.unit!==g.unit.trim()||!['ink','paper'].includes(g.theme)||
 !Number.isInteger(g.entry_frames)||g.entry_frames<0||g.entry_frames>90||!['linear','ease_out','ease_in_out'].includes(g.entry_ease)||
 !Number.isInteger(g.layer)||g.layer< -8||g.layer>8)throw Error('Invalid graphic style, unit, layer or entry frames');
 const h=graphicHeight(g)*g.width*WIDTH/DESIGN_WIDTH/HEIGHT;
 if(![g.width,g.anchor_x,g.anchor_y].every(Number.isFinite)||g.width<(portrait?.72:.48)||g.width>.86||
    g.anchor_x-g.width/2<.035||g.anchor_x+g.width/2>.965||g.anchor_y-h/2<.035||g.anchor_y+h/2>.965)throw Error('Graphic base rectangle must fit canvas safe area; adjust anchor or width');
 return g;
}
export function graphicPreset(preset,frames=90){
 const metric=preset==='graphic:metric',portrait=preset==='graphic:portrait_columns';
 if(!metric&&!portrait&&preset!=='graphic:comparison')return null;
 return {
   title:metric?'Sample metric':'Sample comparison',
   spec:{
     kind:metric?'metric':'comparison',
     items:metric?[{label:'Example value',value:64}]:[{label:'Sample A',value:35},{label:'Sample B',value:65}],
     subtitle:'Demo values · replace with your data',unit:'%',theme:'ink',
     anchor_x:.5,anchor_y:portrait?.5:.63,width:portrait?.82:.78,layer:0,
     ...(portrait?{layout:'portrait_columns',source:''}:{}),
     entry_frames:Math.max(0,Math.min(18,Math.floor(frames)-1)),entry_ease:'ease_out'
   }
 };
}
const layer=c=>c.diagram?.layer??c.graphic?.layer??0;
export function graphicLayers(clips,t){
 return clips.map((clip,index)=>({clip,index}))
 .filter(({clip})=>clip.track==='Graphics'&&frameContains(clip,t))
 .sort((a,b)=>layer(a.clip)-layer(b.clip)||a.index-b.index)
 .map(({clip})=>clip);
}
export function revealProgress(c,t,fps){
 const frames=c.graphic?.entry_frames||0;
 if(!frames)return 1;
 // motion_offset belongs to the original clip. It increases on split/trim,
 // so bar reveal never restarts at the new cut edge.
 const frame=Math.round((t-c.start+(c.motion_offset||0))*fps*1e6)/1e6;
 const u=clamp(frame/frames,0,1),curve=CURVES[c.graphic.entry_ease]||CURVES.ease_out;
 return bezier(curve,u);
}
export function scaleMaximum(g){
 return g.unit==='%'?100:Math.max(1,...g.items.map(x=>x.value));
}
export function cardTransform(c,t,fps){
 const g=c.graphic,m=motion(c,t,fps);
 const scale=g.width*WIDTH/DESIGN_WIDTH*m.s;
 return{x:g.anchor_x*WIDTH+m.x,y:g.anchor_y*HEIGHT+m.y,scale,alpha:m.alpha,rotation:m.rotation,height:graphicHeight(g)};
}
export function graphicAnchor(c,t,fps){
 const tr=cardTransform(c,t,fps);
 if(tr.alpha<.025)return null;
 const x=DESIGN_WIDTH/2-48,y=-tr.height/2+42;
 return{x:(tr.x+tr.scale*(x*Math.cos(tr.rotation)-y*Math.sin(tr.rotation)))/WIDTH,
 y:(tr.y+tr.scale*(x*Math.sin(tr.rotation)+y*Math.cos(tr.rotation)))/HEIGHT};
}
const rgb=hex=>[1,3,5].map(i=>parseInt(hex.slice(i,i+2),16));
const hex=arr=>'#'+arr.map(n=>Math.round(n).toString(16).padStart(2,'0')).join('');
const lum=v=>v.map(n=>{const x=n/255;return x<=.04045?x/12.92:((x+.055)/1.055)**2.4}).reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0);
export function readableAccent(accent,bg){
 const a=rgb(/^#[0-9a-f]{6}$/i.test(accent||'')?accent:'#bdec55'),b=rgb(bg),l=lum(b);
 const target=l>.4?[36,25,68]:[255,255,255];
 // Keep chosen hue, only shift toward contrasting light/dark until decorative
 // and chart strokes have >=3:1 luminance contrast. Text uses fixed ink/muted.
 for(let i=0;i<=20;i++){
  const p=i/20,c=a.map((v,k)=>Math.round(v*(1-p)+target[k]*p)),m=lum(c);
  if((Math.max(l,m)+.05)/(Math.min(l,m)+.05)>=3)return hex(c);
 }
 return hex(target);
}
const numberFormat=new Intl.NumberFormat('en-US',{useGrouping:true,maximumFractionDigits:2,minimumFractionDigits:0});
export const numberLabel=(value,unit='')=>numberFormat.format(value)+(unit?(unit==='%'?'%':' '+unit):'');
function rounded(ctx,x,y,w,h,r){
 if(w<=0||h<=0)return false;
 ctx.beginPath();ctx.roundRect(x,y,w,h,Math.min(r,w/2,h/2));return true;
}
function fillRound(ctx,x,y,w,h,r,color){
 if(!rounded(ctx,x,y,w,h,r))return;
 ctx.fillStyle=color;ctx.fill();
}
function fitted(ctx,text,width,size,min=18,weight=700){
 let n=size;
 ctx.font=`${weight} ${n}px system-ui, sans-serif`;
 while(n>min&&ctx.measureText(text).width>width){n-=2;ctx.font=`${weight} ${n}px system-ui, sans-serif`}
 if(ctx.measureText(text).width<=width)return{text,size:n};
 const chars=[...text];
 while(chars.length&&ctx.measureText(chars.join('')+'…').width>width)chars.pop();
 return{text:chars.join('')+'…',size:n};
}
function write(ctx,text,x,y,width,size,weight,color,align='left',min=18){
 const fit=fitted(ctx,text,width,size,min,weight);ctx.fillStyle=color;ctx.textAlign=align;ctx.textBaseline='alphabetic';ctx.fillText(fit.text,x,y);
 return fit;
}
function header(ctx,c,g,p,accent,h){
 const left=-380+32,right=380-32,top=-h/2;
 ctx.fillStyle=accent;fillRound(ctx,left,top+29,7,33,3,accent);
 write(ctx,c.text,left+20,top+55,right-left-22,38,760,p.ink,'left',24);
 if(g.subtitle)write(ctx,g.subtitle,left+20,top+84,right-left-22,23,500,p.muted,'left',18);
 ctx.strokeStyle=p.border;ctx.lineWidth=1.4;ctx.beginPath();ctx.moveTo(left,top+102);ctx.lineTo(right,top+102);ctx.stroke();
}
function metric(ctx,g,p,accent,h,progress){
 const item=g.items[0],left=-348,top=-h/2;
 const unit=g.unit||'',isPercent=unit==='%';
 const right=isPercent?128:348;
 write(ctx,item.label,left,top+147,right-left,25,590,p.muted,'left',19);
 const text=numberLabel(item.value,unit);
 write(ctx,text,left,top+231,right-left-8,83,760,p.ink,'left',34);
 write(ctx,isPercent?'PERCENTAGE':'VALUE',left,top+267,right-left,17,760,accent,'left',16);
 if(isPercent){
  const cx=232,cy=top+204,r=68;ctx.lineCap='round';ctx.lineWidth=17;
  ctx.strokeStyle=p.rail;ctx.beginPath();ctx.arc(cx,cy,r,-Math.PI/2,Math.PI*1.5);ctx.stroke();
  const fraction=clamp(item.value/100*progress,0,1);
  if(fraction>0){ctx.strokeStyle=accent;ctx.beginPath();ctx.arc(cx,cy,r,-Math.PI/2,-Math.PI/2+fraction*Math.PI*2);ctx.stroke()}
  write(ctx,'%',cx,cy+12,55,33,750,p.muted,'center',24);
 }else{
  // Honest metric with no implied total. Decorative accent rule, not a fake gauge.
  fillRound(ctx,left,top+282,right-left,4,2,p.rail);
  fillRound(ctx,left,top+282,(right-left)*progress,4,2,accent);
 }
}
function comparison(ctx,g,p,accent,h,progress){
 const left=-348,right=348,top=-h/2,maximum=scaleMaximum(g);
 for(let i=0;i<g.items.length;i++){
  const item=g.items[i],y=top+118+i*64;
  const val=numberLabel(item.value,g.unit);
  // Values never overlap labels, even large grouped numbers with a unit.
  write(ctx,item.label,left,y+19,330,25,650,p.ink,'left',18);
  write(ctx,val,right,y+19,345,27,740,p.ink,'right',18);
  fillRound(ctx,left,y+30,right-left,18,9,p.rail);
  const fraction=clamp(item.value/maximum*progress,0,1);
  if(fraction>0)fillRound(ctx,left,y+30,(right-left)*fraction,18,9,accent);
 }
 const y=top+120+g.items.length*64;
 write(ctx,'0',left,y+14,80,18,570,p.muted,'left',16);
 write(ctx,numberLabel(maximum,g.unit),right,y+14,220,18,570,p.muted,'right',16);
}
// Portrait comparison is a separate original design, leaving old horizontal
// drawing and measurements byte-for-byte untouched.
const PORTRAIT_COLORS={
 ink:{bg:'#171f2a',surface:'#202c39',border:'#364655',ink:'#f5f0e3',muted:'#b1c0c4',rail:'#485964',shadow:'#10141a',secondary:'#4acec8'},
 paper:{bg:'#f8f1e3',surface:'#ece3d1',border:'#c8ba9f',ink:'#253434',muted:'#4b5f60',rail:'#a3b1a9',shadow:'#3e4339',secondary:'#337b79'}
};
const portraitFont=(size,weight)=>String(weight)+" "+String(size)+'px "DejaVu Sans", "Liberation Sans", Arial, sans-serif';
const portraitCache=new Map();
let portraitMeter=null;
function meterFor(ctx){
 if(!ctx.canvas||typeof document==='undefined')return ctx;
 if(!portraitMeter){const el=document.createElement('canvas');el.width=el.height=1;portraitMeter=el.getContext('2d')}
 return portraitMeter||ctx;
}
export function portraitFit(ctx,text,width,nominal,min,maxLines=1,weight=700){
 const key=JSON.stringify([text,width,nominal,min,maxLines,weight]);
 if(portraitCache.has(key)){const v=portraitCache.get(key);portraitCache.delete(key);portraitCache.set(key,v);return v}
 const meter=meterFor(ctx);
 const attempt=size=>{
  meter.font=portraitFont(size,weight);meter.textAlign='left';meter.textBaseline='alphabetic';
  const measure=t=>{const m=meter.measureText(t);return Math.max(m.width,Math.max(0,m.actualBoundingBoxLeft||0)+Math.max(0,m.actualBoundingBoxRight||0))};
  const lines=maxLines===1?[text]:wrapText(text,width,measure),widths=lines.map(measure);
  return {size,lines,valid:lines.length<=maxLines&&widths.every(n=>n<=width+.01),widths};
 };
 // Binary search a monotonic fit budget, then retain all text even if only a
 // sub-legible preview is possible. Strict capture rejects that case.
 function largest(lo,hi){
  let best=null;while(lo<=hi){const middle=Math.floor((lo+hi)/2),a=attempt(middle);if(a.valid){best=a;lo=middle+1}else hi=middle-1}return best;
 }
 const result=largest(min,nominal)||largest(1,min-1)||attempt(1);
 result.legible=result.valid&&result.size>=min;
 portraitCache.set(key,result);if(portraitCache.size>128)portraitCache.delete(portraitCache.keys().next().value);
 return result;
}
export const portraitScaleMaximum=g=>g.unit==='%'?100:(Math.max(0,...g.items.map(x=>x.value))||1);
export function portraitGeometry(g,progress=1,plotTop=365){
 const max=portraitScaleMaximum(g),left=-255,right=348,top=-590+plotTop,baseline=-590+900;
 const plotHeight=baseline-top,slot=(right-left)/g.items.length,barWidth=Math.min(230,slot*.72);
 return {max,left,right,top,baseline,plotHeight,slot,barWidth,bars:g.items.map((x,i)=>{
  const height=plotHeight*clamp(x.value/max*progress,0,1);
  return {x:left+slot*(i+.5),y:baseline-height,width:barWidth,height,value:x.value,label:x.label};
 })};
}
const axisNumber=new Intl.NumberFormat('en-US',{notation:'compact',maximumFractionDigits:2});
const tinyNumber=new Intl.NumberFormat('en-US',{maximumFractionDigits:4});
function tickLabel(v){return v>=1000?axisNumber.format(v):tinyNumber.format(v)}
function portraitText(ctx,f,x,y,color,align='left',weight=700){
 ctx.fillStyle=color;ctx.font=portraitFont(f.size,weight);ctx.textAlign=align;ctx.textBaseline='top';
 f.lines.forEach((line,i)=>ctx.fillText(line,x,y+i*f.size*1.15));
}
export function portraitLayout(ctx,c,g){
 const min=Math.ceil(28/(g.width*WIDTH/DESIGN_WIDTH*(c.scale||1)));
 const geom=portraitGeometry(g),slot=geom.slot;
 const title=portraitFit(ctx,c.text,696,70,min,2,800);
 const sub=[g.subtitle,g.unit].filter(Boolean).join(' · ');
 const subtitle=portraitFit(ctx,sub,696,34,min,2,500);
 const source=portraitFit(ctx,'SOURCE: '+(g.source||'NOT SPECIFIED'),696,30,min,2,500);
 const values=g.items.map(x=>portraitFit(ctx,numberLabel(x.value),slot-12,g.items.length===2?66:48,min,1,800));
 const categories=g.items.map(x=>portraitFit(ctx,x.label,slot-12,40,min,2,700));
 const axisValues=geom.max<1?[0,geom.max]:Array.from({length:5},(_,i)=>geom.max*i/4);
 const axis=axisValues.map(v=>({value:v,fit:portraitFit(ctx,tickLabel(v),86,29,min,1,500)}));
 const subtitleY=56+title.size*1.15*title.lines.length+16;
 const subBottom=sub?subtitleY+subtitle.size*1.15*subtitle.lines.length:subtitleY;
 const plotTop=Math.max(365,subBottom+Math.max(...values.map(v=>v.size))*1.15+24);
 const valid=plotTop<780&&title.legible&&subtitle.legible&&source.legible&&values.every(x=>x.legible)&&categories.every(x=>x.legible)&&axis.every(x=>x.fit.legible);
 const columns={mode:'columns',title,subtitle,source,values,categories,axis,subtitleY,plotTop,legible:valid};
 if(valid)return columns;
 // Keep the same editable portrait card and common zero-based numeric scale.
 // Narrow column slots can make exact long numbers, labels or fractional tick
 // labels unreadable. Switch to full-width rows only if every original string
 // fits at the same minimum logical size, without abbreviation or omission.
 const rowValues=g.items.map(x=>portraitFit(ctx,numberLabel(x.value),326,46,min,1,800));
 const rowCategories=g.items.map(x=>portraitFit(ctx,x.label,350,39,min,2,700));
 const rowAxis=[{value:0,fit:portraitFit(ctx,'0',330,29,min,1,500)},
   {value:geom.max,fit:portraitFit(ctx,numberLabel(geom.max),330,29,min,1,500)}];
 const rowsTop=Math.max(270,subBottom+30),axisY=1009,rowHeight=(axisY-20-rowsTop)/g.items.length;
 const textH=f=>f.lines.length*f.size*1.15;
 const rowsLegible=title.legible&&subtitle.legible&&source.legible&&
   rowValues.every(x=>x.legible)&&rowCategories.every(x=>x.legible)&&rowAxis.every(x=>x.fit.legible)&&
   rowCategories.every((x,i)=>Math.max(textH(x),textH(rowValues[i]))+12+22+15<=rowHeight)&&
   axisY+Math.max(...rowAxis.map(x=>textH(x.fit)))<=1048;
 if(rowsLegible)return {mode:'rows',title,subtitle,source,values:rowValues,categories:rowCategories,
    axis:rowAxis,subtitleY,rowsTop,rowHeight,axisY,legible:true};
 return columns;
}
export function portraitRowGeometry(g,l,progress=1){
 const max=portraitScaleMaximum(g),left=-348,right=348,top=-590;
 return {max,left,right,bars:g.items.map((item,i)=>{
   const y=top+l.rowsTop+i*l.rowHeight;
   const head=Math.max(l.categories[i].lines.length*l.categories[i].size*1.15,
     l.values[i].lines.length*l.values[i].size*1.15);
   return {x:left,y:y+head+12,width:(right-left)*clamp(item.value/max*progress,0,1),
     height:22,labelY:y,value:item.value,label:item.label};
 })};
}
function drawPortraitRows(ctx,g,p,l,accent,progress){
 const geom=portraitRowGeometry(g,l,progress),full=geom.right-geom.left,top=-590;
 for(const [i,b] of geom.bars.entries()){
   const color=b.value===Math.max(...g.items.map(q=>q.value))?accent:p.secondary;
   portraitText(ctx,l.categories[i],geom.left,b.labelY,p.ink,'left',700);
   portraitText(ctx,l.values[i],geom.right,b.labelY,p.ink,'right',800);
   fillRound(ctx,geom.left,b.y,full,b.height,4,p.rail);
   if(b.width>0){ctx.fillStyle=color;ctx.fillRect(b.x,b.y,b.width,b.height)}
 }
 portraitText(ctx,l.axis[0].fit,geom.left,top+l.axisY,p.muted,'left',500);
 portraitText(ctx,l.axis[1].fit,geom.right,top+l.axisY,p.muted,'right',500);
}
function drawPortrait(ctx,c,g,accent,progress,strict){
 const p=PORTRAIT_COLORS[g.theme]||PORTRAIT_COLORS.ink,l=portraitLayout(ctx,c,g),top=-590;
 if(strict&&!l.legible)throw Error('Portrait comparison text below 28 logical px: shorten labels/source, use fewer columns or increase width.');
 // Generous portrait panel, stable grid and direct labels.
 fillRound(ctx,-380,top,760,1180,30,p.bg);
 rounded(ctx,-380,top,760,1180,30);ctx.strokeStyle=p.border;ctx.lineWidth=2;ctx.stroke();
 fillRound(ctx,-348,top+28,64,6,3,accent);
 portraitText(ctx,l.title,-348,top+56,p.ink,'left',800);
 if(g.subtitle||g.unit)portraitText(ctx,l.subtitle,-348,top+l.subtitleY,p.muted,'left',500);
 if(l.mode==='rows')drawPortraitRows(ctx,g,p,l,accent,progress);
 else {
 const geom=portraitGeometry(g,progress,Math.min(780,l.plotTop));
 ctx.lineCap='butt';
 for(const tick of l.axis){
  const y=geom.baseline-geom.plotHeight*tick.value/geom.max;
  ctx.strokeStyle=p.rail;ctx.lineWidth=tick.value===0?3:1.3;ctx.beginPath();ctx.moveTo(geom.left,y);ctx.lineTo(geom.right,y);ctx.stroke();
  portraitText(ctx,tick.fit,geom.left-12,y-tick.fit.size*.54,p.muted,'right',500);
 }
 for(const [i,b] of geom.bars.entries()){
  const color=b.value===geom.max||b.value===Math.max(...g.items.map(q=>q.value))?accent:p.secondary;
  // Flat baseline; rounding only the top is decorative, heights remain exact.
  if(b.height>0){ctx.fillStyle=color;ctx.fillRect(b.x-b.width/2,b.y,b.width,b.height);}
  portraitText(ctx,l.values[i],b.x,b.y-l.values[i].size*1.15-12,p.ink,'center',800);
  portraitText(ctx,l.categories[i],b.x,geom.baseline+24,p.ink,'center',700);
 }
 }
 fillRound(ctx,-348,top+1048,696,2,1,p.rail);
 portraitText(ctx,l.source,-348,top+1071,p.muted,'left',500);
 if(!l.legible&&!strict){
  const warning=portraitFit(ctx,'TEXT TOO SMALL · EDIT CARD',696,29,20,1,800);
  fillRound(ctx,-348,top+1007,696,39,6,'#8d3232');portraitText(ctx,warning,0,top+1012,'#fff','center',800);
 }
}
export function drawGraphic(ctx,c,t,fps,strict=false){
 const g=c.graphic;if(!g)return false;
 const tr=cardTransform(c,t,fps),p=COLORS[g.theme]||COLORS.ink,accent=readableAccent(c.color,p.bg);
 const progress=revealProgress(c,t,fps),h=tr.height;
 ctx.save();
 try{
  ctx.globalAlpha*=clamp(tr.alpha,0,1);
  ctx.translate(tr.x,tr.y);ctx.scale(tr.scale,tr.scale);ctx.rotate(tr.rotation);
  if(g.layout==='portrait_columns'){drawPortrait(ctx,c,g,readableAccent(c.color,(PORTRAIT_COLORS[g.theme]||PORTRAIT_COLORS.ink).bg),progress,strict);return true}
  // Layered panel depth with no raster blur; preview/export share exact math.
  ctx.save();ctx.globalAlpha*=.38;fillRound(ctx,-375,-h/2+16,760,h,28,p.shadow);ctx.restore();
  fillRound(ctx,-380,-h/2,760,h,28,p.bg);
  rounded(ctx,-380,-h/2,760,h,28);ctx.lineWidth=2;ctx.strokeStyle=p.border;ctx.stroke();
  header(ctx,c,g,p,accent,h);
  if(g.kind==='metric')metric(ctx,g,p,accent,h,progress);else comparison(ctx,g,p,accent,h,progress);
 }finally{ctx.restore()}
 return true;
}
// Inspector mounts once; ordinary Graphics text, Caption and Media are not
// converted or modified. Values are editable as individual data rows.
const $=id=>document.getElementById(id);
function label(panel,text,el){const row=document.createElement('label');row.append(document.createTextNode(text+' '),el);panel.append(row);return row;}
function select(id,options){const el=document.createElement('select');el.id=id;for(const [v,n]of options)el.add(new Option(n,v));return el;}
function input(id,type,attrs={}){const el=document.createElement('input');Object.assign(el,{id,type,...attrs});return el;}
let selectedId=null;
function visibleRows(){
 const metric=$('graphicKind').value==='metric',n=metric?1:Number($('graphicCount').value);
 $('graphicCount').parentElement.hidden=metric;
 $('graphicLayout').parentElement.hidden=metric;
 $('graphicSource').parentElement.hidden=metric||$('graphicLayout').value!=='portrait_columns';
 for(let i=0;i<4;i++)$('graphicRow'+i).hidden=i>=n;
}
export function installGraphicInspector(onSelect){
 // Overlapping Graphics share the same timeline lane. Provide an independent
 // clip selector so an obscured lower card is still directly editable.
 const picker=select('graphicLayerClip',[]),pickerField=document.createElement('label');
 pickerField.id='graphicLayerField';pickerField.hidden=true;
 pickerField.append(document.createTextNode('Graphics clip '),picker);
 picker.onchange=()=>onSelect?.(picker.value);
 const panel=document.createElement('details');panel.id='motionCard';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Motion card · data & layout';panel.append(summary);
 const hint=document.createElement('small');hint.className='effect-help';hint.textContent='Use Text above for title. Values are displayed exactly; bars animate from zero. Demo data is not a factual claim.';panel.append(hint);
 label(panel,'Card type',select('graphicKind',[['metric','Metric / % ring'],['comparison','Comparison bars']]));
 label(panel,'Comparison layout',select('graphicLayout',[['horizontal','Horizontal bars (classic)'],['portrait_columns','Portrait columns']]));
 label(panel,'Source / attribution',input('graphicSource','text',{maxLength:84,placeholder:'Exact source you supplied'}));
 label(panel,'Subtitle',input('graphicSubtitle','text',{maxLength:70}));
 label(panel,'Unit',input('graphicUnit','text',{maxLength:12,placeholder:'e.g. %, kg, ms'}));
 label(panel,'Rows',select('graphicCount',[['2','2 rows'],['3','3 rows'],['4','4 rows']]));
 const rows=document.createElement('div');rows.className='graphic-data-rows';panel.append(rows);
 for(let i=0;i<4;i++){
  const block=document.createElement('div');block.id='graphicRow'+i;block.className='graphic-data-row';
  label(block,'Label '+(i+1),input('graphicLabel'+i,'text',{maxLength:20}));
  label(block,'Value '+(i+1),input('graphicValue'+i,'number',{min:0,max:1e9,step:.01}));
  rows.append(block);
 }
 label(panel,'Theme',select('graphicTheme',[['ink','Obsidian / dark'],['paper','Ivory / light']]));
 label(panel,'Center X',input('graphicX','number',{min:.035,max:.965,step:.01}));
 label(panel,'Center Y',input('graphicY','number',{min:.035,max:.965,step:.01}));
 label(panel,'Width',input('graphicWidth','number',{min:.48,max:.86,step:.01}));
 label(panel,'Layer',input('graphicLayer','number',{min:-8,max:8,step:1}));
 label(panel,'Reveal frames',input('graphicEntry','number',{min:0,max:90,step:1}));
 label(panel,'Reveal curve',select('graphicEase',[['linear','Linear'],['ease_out','Ease out'],['ease_in_out','Ease in/out']]));
 const portraitNote=document.createElement('small');portraitNote.id='graphicPortraitHint';portraitNote.className='effect-help';portraitNote.hidden=true;panel.append(portraitNote);
 const note=document.createElement('small');note.className='effect-help';note.textContent='Higher layer draws on top; normalized center/width keep base card inside safe bounds. Existing position, scale and opacity keyframes still apply. Splits retain reveal timing. Click Apply to persist.';panel.append(note);
 $('clipColor').parentElement.before(pickerField,panel);
 $('graphicKind').onchange=visibleRows;$('graphicCount').onchange=visibleRows;
 $('graphicLayout').onchange=()=>{if($('graphicLayout').value==='portrait_columns'){$('graphicX').value=.5;$('graphicY').value=.5;$('graphicWidth').value=.82}visibleRows()};
}
export function syncGraphicInspector(c,locked,project){
 const panel=$('motionCard');if(!panel)return;
 const graphics=(project?.clips||[]).filter(x=>x.track==='Graphics').sort((a,b)=>a.start-b.start||layer(a)-layer(b));
 const picker=$('graphicLayerClip'),pickerField=$('graphicLayerField');
 pickerField.hidden=c?.track!=='Graphics'||graphics.length<2;picker.disabled=locked||pickerField.hidden;
 picker.replaceChildren(...graphics.map(x=>new Option(`${x.text||'Graphic'} · L${layer(x)} · ${x.start.toFixed(2)}s`,x.id)));
 picker.value=c?.id||'';
 const g=c?.track==='Graphics'?c.graphic:null;
 panel.hidden=!g;for(const el of panel.querySelectorAll('input,select'))el.disabled=locked||!g;
 if(!g){selectedId=null;return}
 if(selectedId!==c.id){selectedId=c.id;panel.open=true;}
 for(const [id,v]of Object.entries({graphicKind:g.kind,graphicLayout:g.layout||'horizontal',graphicSource:g.source||'',graphicSubtitle:g.subtitle,graphicUnit:g.unit,graphicCount:String(Math.max(2,g.items.length)),graphicTheme:g.theme,graphicX:g.anchor_x,graphicY:g.anchor_y,graphicWidth:g.width,graphicLayer:g.layer,graphicEntry:g.entry_frames,graphicEase:g.entry_ease}))$(id).value=v;
 for(let i=0;i<4;i++){
  $('graphicLabel'+i).value=g.items[i]?.label||`Item ${i+1}`;
  $('graphicValue'+i).value=g.items[i]?.value??0;
 }
 visibleRows();
 const hint=$('graphicPortraitHint');hint.hidden=g.layout!=='portrait_columns';
 if(!hint.hidden){const ctx=document.createElement('canvas').getContext('2d'),l=portraitLayout(ctx,c,g);hint.textContent=l.legible?(l.mode==='rows'?'Portrait rows keep exact values readable at 28 logical px or larger. Same shared zero-based scale; base position and source text remain editable.':'Portrait column labels fit at 28 logical px or larger. Base position and source text remain editable.'):'Portrait text below 28 logical px. Shorten labels/source, increase base width, or reduce number of columns before export.'}
}
export function readGraphic(title){
 const kind=$('graphicKind').value,count=kind==='metric'?1:Number($('graphicCount').value),items=[],layout=kind==='comparison'?$('graphicLayout').value:'horizontal';
 for(let i=0;i<count;i++)items.push({label:$('graphicLabel'+i).value.trim(),value:$('graphicValue'+i).valueAsNumber});
 return validateGraphic({kind,items,...(layout==='portrait_columns'?{layout,source:$('graphicSource').value.trim()}:{}),subtitle:$('graphicSubtitle').value.trim(),unit:$('graphicUnit').value.trim(),
   theme:$('graphicTheme').value,anchor_x:$('graphicX').valueAsNumber,anchor_y:$('graphicY').valueAsNumber,width:$('graphicWidth').valueAsNumber,
   layer:$('graphicLayer').valueAsNumber,entry_frames:$('graphicEntry').valueAsNumber,entry_ease:$('graphicEase').value},title);
}
