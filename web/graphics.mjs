// Original editable native motion cards. Rendering is deterministic at an
// exact frame; the same functions serve live Canvas and encoder capture.
import {motion,bezier,CURVES,clamp,frameContains} from './motion.mjs';
const DESIGN_WIDTH=760, WIDTH=1080, HEIGHT=1920;
const COLORS={
 ink:{bg:'#15112b',surface:'#27203e',border:'#514768',ink:'#faf7ff',muted:'#c5bcd7',rail:'#39324d',shadow:'#080616'},
 paper:{bg:'#fbf4e7',surface:'#eee6d7',border:'#d0c5b5',ink:'#25203a',muted:'#514a62',rail:'#d9d0c3',shadow:'#473b50'}
};
const isPlain=s=>typeof s==='string'&&![...s].some(c=>/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(c));
const textOk=(s,max,required=false)=>isPlain(s)&&[...s].length<=max&&(!required||s.trim().length>0);
const valueOk=v=>Number.isFinite(v)&&v>=0&&v<=1e9&&Math.abs(Math.round(v*100)-v*100)<=.0001;
export const graphicHeight=g=>g.kind==='metric'?304:150+g.items.length*64;
export function validateGraphic(g,title){
 if(!textOk(title,42,true))throw Error('Graphic title must be nonempty and at most 42 characters');
 if(!['metric','comparison'].includes(g.kind)||!Array.isArray(g.items)||(g.kind==='metric'?g.items.length!==1:g.items.length<2||g.items.length>4))throw Error('A metric needs one row; comparison needs two to four rows');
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
 if(![g.width,g.anchor_x,g.anchor_y].every(Number.isFinite)||g.width<.48||g.width>.86||
    g.anchor_x-g.width/2<.035||g.anchor_x+g.width/2>.965||g.anchor_y-h/2<.035||g.anchor_y+h/2>.965)throw Error('Graphic base rectangle must fit canvas safe area; adjust anchor or width');
 return g;
}
export function graphicPreset(preset,frames=90){
 const metric=preset==='graphic:metric';
 if(!metric&&preset!=='graphic:comparison')return null;
 return {
   title:metric?'Sample metric':'Sample comparison',
   spec:{
     kind:metric?'metric':'comparison',
     items:metric?[{label:'Example value',value:64}]:[{label:'Sample A',value:35},{label:'Sample B',value:65}],
     subtitle:'Demo values · replace with your data',unit:'%',theme:'ink',
     anchor_x:.5,anchor_y:.63,width:.78,layer:0,
     entry_frames:Math.max(0,Math.min(18,Math.floor(frames)-1)),entry_ease:'ease_out'
   }
 };
}
export function graphicLayers(clips,t){
 return clips.map((clip,index)=>({clip,index}))
 .filter(({clip})=>clip.track==='Graphics'&&frameContains(clip,t))
 .sort((a,b)=>(a.clip.graphic?.layer||0)-(b.clip.graphic?.layer||0)||a.index-b.index)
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
export function drawGraphic(ctx,c,t,fps){
 const g=c.graphic;if(!g)return false;
 const tr=cardTransform(c,t,fps),p=COLORS[g.theme]||COLORS.ink,accent=readableAccent(c.color,p.bg);
 const progress=revealProgress(c,t,fps),h=tr.height;
 ctx.save();
 try{
  ctx.globalAlpha*=clamp(tr.alpha,0,1);
  ctx.translate(tr.x,tr.y);ctx.scale(tr.scale,tr.scale);ctx.rotate(tr.rotation);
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
 const note=document.createElement('small');note.className='effect-help';note.textContent='Higher layer draws on top; normalized center/width keep base card inside safe bounds. Existing position, scale and opacity keyframes still apply. Splits retain reveal timing. Click Apply to persist.';panel.append(note);
 $('clipColor').parentElement.before(pickerField,panel);
 $('graphicKind').onchange=visibleRows;$('graphicCount').onchange=visibleRows;
}
export function syncGraphicInspector(c,locked,project){
 const panel=$('motionCard');if(!panel)return;
 const graphics=(project?.clips||[]).filter(x=>x.track==='Graphics').sort((a,b)=>a.start-b.start||(a.graphic?.layer||0)-(b.graphic?.layer||0));
 const picker=$('graphicLayerClip'),pickerField=$('graphicLayerField');
 pickerField.hidden=c?.track!=='Graphics'||graphics.length<2;picker.disabled=locked||pickerField.hidden;
 picker.replaceChildren(...graphics.map(x=>new Option(`${x.text||'Graphic'} · L${x.graphic?.layer||0} · ${x.start.toFixed(2)}s`,x.id)));
 picker.value=c?.id||'';
 const g=c?.track==='Graphics'?c.graphic:null;
 panel.hidden=!g;for(const el of panel.querySelectorAll('input,select'))el.disabled=locked||!g;
 if(!g){selectedId=null;return}
 if(selectedId!==c.id){selectedId=c.id;panel.open=true;}
 for(const [id,v]of Object.entries({graphicKind:g.kind,graphicSubtitle:g.subtitle,graphicUnit:g.unit,graphicCount:String(Math.max(2,g.items.length)),graphicTheme:g.theme,graphicX:g.anchor_x,graphicY:g.anchor_y,graphicWidth:g.width,graphicLayer:g.layer,graphicEntry:g.entry_frames,graphicEase:g.entry_ease}))$(id).value=v;
 for(let i=0;i<4;i++){
  $('graphicLabel'+i).value=g.items[i]?.label||`Item ${i+1}`;
  $('graphicValue'+i).value=g.items[i]?.value??0;
 }
 visibleRows();
}
export function readGraphic(title){
 const kind=$('graphicKind').value,count=kind==='metric'?1:Number($('graphicCount').value),items=[];
 for(let i=0;i<count;i++)items.push({label:$('graphicLabel'+i).value.trim(),value:$('graphicValue'+i).valueAsNumber});
 return validateGraphic({kind,items,subtitle:$('graphicSubtitle').value.trim(),unit:$('graphicUnit').value.trim(),
   theme:$('graphicTheme').value,anchor_x:$('graphicX').valueAsNumber,anchor_y:$('graphicY').valueAsNumber,width:$('graphicWidth').valueAsNumber,
   layer:$('graphicLayer').valueAsNumber,entry_frames:$('graphicEntry').valueAsNumber,entry_ease:$('graphicEase').value},title);
}
