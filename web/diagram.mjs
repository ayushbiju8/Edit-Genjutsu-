// Data-only normalized diagram layers. Same deterministic Canvas path for
// live preview and strict encoding; no DOM content is used as render input.
import {motion,clamp,bezier,CURVES} from './motion.mjs';
const W=1080,H=1920;
const kinds=['rect','ellipse','line','arrow','label'];
const color=s=>typeof s==='string'&&(s==='none'||/^#[0-9a-f]{6}$/i.test(s));
const inRange=(n,a,b)=>Number.isFinite(n)&&n>=a&&n<=b;
const int=(n,a,b)=>Number.isInteger(n)&&inRange(n,a,b);
const plain=s=>typeof s==='string'&&[...s].length<=48&&!/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(s);
export function validateDiagram(d){
 if(!int(d.layer,-8,8)||!Array.isArray(d.primitives)||d.primitives.length<1||d.primitives.length>24)throw Error('Diagram requires 1–24 primitive layers and clip layer -8..8');
 for(const p of d.primitives){
  if(!['fade','wipe','lift'].includes(p.reveal_style||'fade')||(p.reveal_style==='wipe'&&p.kind!=='rect')||(p.reveal_style==='lift'&&p.kind!=='label')||!kinds.includes(p.kind)||![p.x,p.y,p.x2,p.y2,p.opacity].every(v=>inRange(v,0,1))||
    !color(p.fill)||!color(p.stroke)||!inRange(p.stroke_width,1,24)||!int(p.font_size,24,128)||
    !int(p.enter_frame,0,180)||!int(p.enter_frames,0,60)||!plain(p.text))throw Error('Invalid diagram geometry, colors, text or reveal timing');
  const dx=p.x2-p.x,dy=p.y2-p.y;
  if(['line','arrow'].includes(p.kind)){
   if(Math.max(Math.abs(dx),Math.abs(dy))<.015||p.stroke==='none'||p.text!=='')throw Error('Lines/arrows need distinct endpoints and visible stroke, no text');
  }else{
   if(dx<.035||dy<.025)throw Error('Boxes need positive normalized bounds');
   if(p.kind==='label'?(p.fill==='none'||!p.text.trim()):(p.text!==''||(p.fill==='none'&&p.stroke==='none')))throw Error('Labels need text and fill; shapes need visible paint and no text');
  }
 }
 return d;
}
function primitive(kind,x,y,x2,y2,opts={}){
 return {kind,x,y,x2,y2,fill:'#2e394a',stroke:'none',stroke_width:4,text:'',font_size:42,opacity:1,enter_frame:0,enter_frames:10,...opts};
}
export function diagramPreset(frames=90){
 const last=Math.max(0,frames-1),timing=n=>({enter_frame:Math.min(last,n),enter_frames:Math.min(12,Math.max(0,last-n))});
 const p=[primitive('rect',.065,.23,.935,.77,{fill:'#122135',stroke:'#415471',stroke_width:3,...timing(0)}),
  primitive('label',.12,.26,.88,.32,{text:'SIGNAL FLOW',fill:'#e6eefc',font_size:54,...timing(2)}),
  primitive('label',.12,.315,.88,.35,{text:'Editable native diagram',fill:'#9eafcb',font_size:31,...timing(2)}),
  primitive('arrow',.50,.445,.50,.505,{stroke:'#83e6d1',stroke_width:8,...timing(17)}),
  primitive('arrow',.50,.57,.50,.63,{stroke:'#83e6d1',stroke_width:8,...timing(30)})];
 for(const [top,bottom,label,i] of [[.375,.445,'01  Input',4],[.505,.57,'02  Process',18],[.63,.695,'03  Output',31]]){
  p.push(primitive('rect',.22,top,.78,bottom,{fill:i===18?'#1c625c':'#253c55',stroke:'#6ba5b2',stroke_width:3,...timing(i)}),
    primitive('label',.25,top+.005,.75,bottom-.005,{text:label,fill:'#f4f8ff',font_size:43,...timing(i)}));
 }
 return {title:'Signal flow',spec:validateDiagram({layer:0,primitives:p})};
}
export function reveal(p,c,t,fps){
 const f=(t-c.start+(c.motion_offset||0))*fps;
 if(f+1e-6<p.enter_frame)return 0;
 return p.enter_frames===0?1:bezier(CURVES.ease_out,clamp((f-p.enter_frame)/p.enter_frames,0,1));
}
export function diagramAnchor(c,t,fps){
 const m=motion(c,t,fps);
 if(m.alpha<.025)return null;
 const p=c.diagram.primitives.find(x=>reveal(x,c,t,fps)*x.opacity>.025);
 if(!p)return null;
 const x=(p.x+p.x2)*W/2-W/2,y=(p.y+p.y2)*H/2-H/2,cos=Math.cos(m.rotation),sin=Math.sin(m.rotation);
 const a={x:(W/2+m.x+m.s*(x*cos-y*sin))/W,y:(H/2+m.y+m.s*(x*sin+y*cos))/H};
 return a.x>=0&&a.x<=1&&a.y>=0&&a.y<=1?a:null;
}
// Match the renderer's font and box, including Canvas maxWidth as a final
// bound, but size text proportionally rather than horizontally squeezing it.
// A nominal font size alone is not a legibility guarantee.
const MIN_LABEL_PX=28;
const labelFont=size=>'700 '+size+'px system-ui,sans-serif';
export function fitDiagramLabel(ctx,p,scale=1){
 const w=(p.x2-p.x)*W,h=(p.y2-p.y)*H,maxWidth=Math.max(1,w-10);
 let size=Math.min(p.font_size,h*.82);
 ctx.save();
 for(let i=0;i<2;i++){
  ctx.font=labelFont(size);const width=ctx.measureText(p.text).width;
  if(width<=maxWidth||width<=0)break;
  size=Math.max(.1,size*maxWidth/width);
 }
 ctx.font=labelFont(size);
 const measuredWidth=ctx.measureText(p.text).width;
 // If font metrics round slightly at a fractional size, maxWidth may still
 // apply a tiny final compression. Include that in the effective lower bound.
 const effective=size*Math.min(1,maxWidth/Math.max(1,measuredWidth))*Math.abs(scale);
 ctx.restore();
 return {size,maxWidth,effective,readable:effective+1e-6>=MIN_LABEL_PX};
}
function onCanvas(p,m){
 const cos=Math.cos(m.rotation),sin=Math.sin(m.rotation);
 const points=[[p.x,p.y],[p.x2,p.y],[p.x,p.y2],[p.x2,p.y2]].map(([x,y])=>{
  const dx=x*W-W/2,dy=y*H-H/2;
  return [W/2+m.x+m.s*(dx*cos-dy*sin),H/2+m.y+m.s*(dx*sin+dy*cos)];
 });
 const xs=points.map(p=>p[0]),ys=points.map(p=>p[1]);
 return Math.min(...xs)<W&&Math.max(...xs)>0&&Math.min(...ys)<H&&Math.max(...ys)>0;
}
export function drawDiagram(ctx,c,t,fps,strict=false){
 const m=motion(c,t,fps);
 ctx.save();ctx.translate(W/2+m.x,H/2+m.y);ctx.rotate(m.rotation);ctx.scale(m.s,m.s);ctx.translate(-W/2,-H/2);
 for(const [i,p] of c.diagram.primitives.entries()){
  const progress=reveal(p,c,t,fps),style=p.reveal_style||'fade';
  const alpha=m.alpha*p.opacity*(style==='wipe'?(progress>0?1:0):progress);if(alpha<=0)continue;
  const x=p.x*W,y=p.y*H,x2=p.x2*W,y2=p.y2*H,w=x2-x,h=y2-y;
  ctx.save();ctx.globalAlpha*=alpha;
  if(style==='wipe'){ctx.beginPath();ctx.rect(x,y,w*progress,h);ctx.clip()}
ctx.lineWidth=p.stroke_width;ctx.lineJoin='round';ctx.lineCap='round';ctx.strokeStyle=p.stroke==='none'?'#000000':p.stroke;ctx.fillStyle=p.fill==='none'?'#000000':p.fill;
  if(p.kind==='label'){
   const fit=fitDiagramLabel(ctx,p,m.s);
   // Ignore effectively transparent or wholly off-canvas entry frames.
   // Verify every otherwise visible exported frame, including edited keys.
   if(strict&&alpha>.025&&onCanvas(p,m)&&!fit.readable){
    ctx.restore();ctx.restore();
    throw Error('Diagram label '+(i+1)+' in "'+(c.text||'Diagram')+'" is below 28 logical px at frame '+Math.round(t*fps)+'. Enlarge its box, shorten the text or increase label / clip scale before export.');
   }
   ctx.beginPath();ctx.rect(x,y,w,h);ctx.clip();
   ctx.font=labelFont(fit.size);ctx.textAlign='center';ctx.textBaseline='middle';
   ctx.fillText(p.text,x+w/2,y+h/2+(style==='lift'?Math.min(20,h*.18)*(1-progress):0),fit.maxWidth);
  }else if(p.kind==='line'||p.kind==='arrow'){
   ctx.beginPath();ctx.moveTo(x,y);ctx.lineTo(x2,y2);ctx.stroke();
   if(p.kind==='arrow'){
    const a=Math.atan2(h,w),len=Math.min(Math.hypot(w,h)*.4,Math.max(18,p.stroke_width*3));
    ctx.fillStyle=p.stroke;ctx.beginPath();ctx.moveTo(x2,y2);ctx.lineTo(x2-len*Math.cos(a-.48),y2-len*Math.sin(a-.48));ctx.lineTo(x2-len*Math.cos(a+.48),y2-len*Math.sin(a+.48));ctx.closePath();ctx.fill();
   }
  }else{
   ctx.beginPath();if(p.kind==='ellipse')ctx.ellipse(x+w/2,y+h/2,w/2,h/2,0,0,Math.PI*2);
   else ctx.roundRect(x,y,w,h,Math.min(22,w*.08,h*.15));
   if(p.fill!=='none')ctx.fill();if(p.stroke!=='none')ctx.stroke();
  }
  ctx.restore();
 }
 ctx.restore();
}
const $=id=>document.getElementById(id);
let draft=null,clipId=null,index=0,snapshot='',hintClip=null,hintTime=0,hintFps=30,labelMeter=null;
const numeric=['x','y','x2','y2','stroke_width','font_size','opacity','enter_frame','enter_frames'];
function control(id,type,attrs={}){const el=document.createElement(type==='select'?'select':'input');el.id=id;if(type!=='select')el.type=type;Object.assign(el,attrs);return el}
function label(panel,title,el){const l=document.createElement('label');l.append(document.createTextNode(title+' '),el);panel.append(l)}
function button(panel,id,title,fn){const b=document.createElement('button');b.type='button';b.id=id;b.textContent=title;b.onclick=fn;panel.append(b);return b}
function currentToDraft(){
 if(!draft)return;
 const p=draft.primitives[index];
 for(const k of numeric)p[k]=$('diagram_'+k).valueAsNumber;
 p.reveal_style=$('diagram_reveal_style').value;if(p.reveal_style==='fade')delete p.reveal_style;
 for(const k of ['kind','fill','stroke','text'])p[k]=$('diagram_'+k).value.trim();
 draft.layer=$('diagramLayer').valueAsNumber;
}
export function refreshDiagramLegibility(t=hintTime,fps=hintFps,useDraftScale=true){
 hintTime=t;hintFps=fps;
 const note=$('diagramLegibility');if(!note||!draft||!hintClip)return;
 const kind=$('diagram_kind').value;
 if(kind!=='label'){note.hidden=true;return}
 const p={kind,text:$('diagram_text').value};
 for(const k of ['x','y','x2','y2','font_size'])p[k]=$('diagram_'+k).valueAsNumber;
 if(![p.x,p.y,p.x2,p.y2,p.font_size].every(Number.isFinite)||p.x2<=p.x||p.y2<=p.y||!p.text.trim()){note.hidden=true;return}
 labelMeter||=document.createElement('canvas').getContext('2d');
 const scale=useDraftScale?$('clipScale').valueAsNumber:hintClip.scale;
 const clip={...hintClip,scale:Number.isFinite(scale)?scale:hintClip.scale};
 const tm=clamp(t,clip.start,clip.start+Math.max(0,clip.duration-1/fps));
 const fit=fitDiagramLabel(labelMeter,p,motion(clip,tm,fps).s);
 note.hidden=false;note.style.color=fit.readable?'':'#ffa2bc';
 note.textContent=(fit.readable?'Label fits at ':'Label below 28 logical px: ')+fit.effective.toFixed(1)+' logical px at this frame. '+(fit.readable?'Export checks animated scale at every visible frame.':'Enlarge the box, shorten text or increase label / clip scale.');
}
function showPrimitive(){
 const p=draft.primitives[index],picker=$('diagramPrimitive');
 picker.replaceChildren(...draft.primitives.map((v,i)=>new Option(`${i+1}. ${v.kind} ${v.text||''}`,String(i))));
 picker.value=index;
 for(const [k,v]of Object.entries(p))$('diagram_'+k).value=v;
 $('diagram_reveal_style').value=p.reveal_style||'fade';
 $('diagramLayer').value=draft.layer;
 $('diagramUp').disabled=index===draft.primitives.length-1;
 $('diagramDown').disabled=index===0;
 $('diagramDelete').disabled=draft.primitives.length===1;
 $('diagramAdd').disabled=draft.primitives.length>=24;
 refreshDiagramLegibility(hintTime,hintFps,false);
}
export function installDiagramInspector(){
 const panel=document.createElement('details');panel.id='diagramPanel';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Native diagram · primitive layers';panel.append(summary);
 const hint=document.createElement('small');hint.className='effect-help';hint.textContent='Edit one primitive at a time. Later list entries paint on top. All positions use canvas fractions 0–1. Apply saves the whole diagram.';panel.append(hint);
 label(panel,'Layer to edit',control('diagramPrimitive','select'));
 const buttons=document.createElement('div');buttons.className='diagram-buttons';panel.append(buttons);
 button(buttons,'diagramAdd','+ Shape',()=>{currentToDraft();if(draft.primitives.length<24){draft.primitives.push(primitive('rect',.36,.38,.64,.47));index=draft.primitives.length-1;showPrimitive()}});
 button(buttons,'diagramDelete','Delete',()=>{currentToDraft();if(draft.primitives.length>1){draft.primitives.splice(index,1);index=Math.min(index,draft.primitives.length-1);showPrimitive()}});
 function move(delta){currentToDraft();const next=index+delta;if(next<0||next>=draft.primitives.length)return;[draft.primitives[index],draft.primitives[next]]=[draft.primitives[next],draft.primitives[index]];index=next;showPrimitive()}
 button(buttons,'diagramUp','Forward',()=>move(1));button(buttons,'diagramDown','Back',()=>move(-1));
 const type=control('diagram_kind','select');for(const k of kinds)type.add(new Option(k,k));label(panel,'Kind',type);
 const revealStyle=control('diagram_reveal_style','select');for(const k of ['fade','wipe','lift'])revealStyle.add(new Option(k,k));label(panel,'Entry animation',revealStyle);
 type.onchange=()=>{revealStyle.value='fade';if(type.value==='label'){if($('diagram_fill').value==='none')$('diagram_fill').value='#ffffff';if(!$('diagram_text').value)$('diagram_text').value='Label'}else $('diagram_text').value='';if(['line','arrow'].includes(type.value)&&$('diagram_stroke').value==='none')$('diagram_stroke').value='#83e6d1'};
 const fields=[['x','Start / left X',0,1,.01],['y','Start / top Y',0,1,.01],['x2','End / right X',0,1,.01],['y2','End / bottom Y',0,1,.01],['stroke_width','Stroke px',1,24,1],['font_size','Label size',24,128,1],['opacity','Opacity',0,1,.05],['enter_frame','Reveal starts (frame)',0,180,1],['enter_frames','Fade frames',0,60,1]];
 for(const [k,t,min,max,step]of fields)label(panel,t,control('diagram_'+k,'number',{min,max,step}));
 for(const [k,t,maxLength]of [['fill','Fill (#hex / none)',7],['stroke','Stroke (#hex / none)',7],['text','Label text',48]])label(panel,t,control('diagram_'+k,'text',{maxLength}));
 label(panel,'Clip layer',control('diagramLayer','number',{min:-8,max:8,step:1}));
 const legibility=document.createElement('small');legibility.id='diagramLegibility';legibility.className='effect-help';legibility.setAttribute('aria-live','polite');legibility.hidden=true;panel.append(legibility);
 panel.addEventListener('input',()=>refreshDiagramLegibility());panel.addEventListener('change',()=>refreshDiagramLegibility());
 $('clipScale').addEventListener('input',()=>refreshDiagramLegibility());
 $('clipColor').parentElement.before(panel);
 $('diagramPrimitive').onchange=e=>{currentToDraft();index=Number(e.target.value);showPrimitive()};
}
export function syncDiagramInspector(c,locked,t=0,fps=30){
 const panel=$('diagramPanel');if(!panel)return;
 const d=c?.diagram;panel.hidden=!d;
 if(!d){clipId=null;draft=null;snapshot='';hintClip=null;return}
 hintClip=c;hintTime=t;hintFps=fps;
 const serialized=JSON.stringify(d);
 if(c.id!==clipId||serialized!==snapshot){const changed=c.id!==clipId;clipId=c.id;draft=structuredClone(d);snapshot=serialized;index=changed?0:Math.min(index,d.primitives.length-1);panel.open=true;showPrimitive()}
 for(const el of panel.querySelectorAll('input,select,button'))el.disabled=locked;
 refreshDiagramLegibility(t,fps,false);
 if(!locked){$('diagramUp').disabled=index===draft.primitives.length-1;$('diagramDown').disabled=index===0;$('diagramDelete').disabled=draft.primitives.length===1;$('diagramAdd').disabled=draft.primitives.length>=24}
}
export function readDiagram(){currentToDraft();return structuredClone(validateDiagram(draft))}
