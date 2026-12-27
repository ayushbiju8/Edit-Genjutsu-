import {motion,clamp} from './motion.mjs';

export function factCardStyle(clip){return clip?.track==='Graphics'&&clip.style==='fact_card'}

export function factCardText(text){
 const [label='',value='',...credit]=String(text??'').replaceAll('\r\n','\n').replaceAll('\r','\n').split('\n');
 return {label:label.trim(),value:value.trim(),source:credit.join(' ').trim()};
}
const out=x=>1-(1-clamp(x,0,1))**3;
function envelope(c,t,fps){
 const age=Math.max(0,Math.round((t-c.start+(c.motion_offset||0))*fps*1e6)/1e6);
 const length=Math.max(1,Math.round((c.duration+(c.motion_offset||0))*fps));
 const span=Math.min(fps*.55,length*.70);
 if(span<2)return[1,1,1,1,1];
 return [out(age/(span*.70)),out(age/(span*.96)),out((age-span*.11)/(span*.50)),out((age-span*.26)/(span*.61)),out((age-span*.48)/(span*.52))];
}
function pose(c,t,fps,spec){
 const W=spec.canvasW||1080,H=spec.canvasH||1920,wide=W>H,m=motion(c,t,fps);
 // Old editorial projects keep the original lower-third exactly. New
 // layouts reserve different portions of the actual canvas for a complete
 // foreground photo; their matching native MediaInsets are authored in Rust.
 const variant=['hero','poster'].includes(c.layout)?c.layout:'editorial';
 let width=Math.min(W*.86,H*(wide?1.36:.72)),height=width*(wide?.325:.39),x=W*.5,y=H*(wide?.70:.68);
 if(variant!=='editorial'){
  width=W*(wide?.43:.86);
  height=H*(wide?.64:variant==='hero'?.25:.22);
  x=W*(wide?(variant==='hero'?.24:.76):.5);
  y=H*(wide?.50:variant==='hero'?.27:.74);
 }
 const [plate,rule,label,value,source]=envelope(c,t,fps);
 return {W,H,width,height,wide,variant,x:x+m.x,y:y+m.y+(1-plate)*height*.077,
  angle:m.rotation,scale:m.s,alpha:m.alpha,plate,rule,label,value,source};
}
// Fit actual glyphs without eliding, reformatting or interpreting factual data.
// Canvas maxWidth is only an emergency guard against font metric rounding.
function fit(ctx,text,weight,size,w,h,family='system-ui, sans-serif'){
 const words=text.split(/\s+/u), cp=s=>Array.from(s);
 for(let z=Math.floor(size);z>=1;z=Math.max(1,Math.floor(z*.91))){
  ctx.font=`${weight} ${z}px ${family}`;
  const step=z*1.10,lines=[];
  let row='';
  for(const word of words){
   const next=row?row+' '+word:word;
   if(ctx.measureText(next).width<=w){row=next;continue}
   if(row){lines.push(row);row=''}
   if(ctx.measureText(word).width<=w){row=word;continue}
   for(const ch of cp(word)){
    if(row&&ctx.measureText(row+ch).width>w){lines.push(row);row=ch}
    else row+=ch;
   }
  }
  if(row)lines.push(row);
  if(z===1||lines.length*step<=h)return{font:ctx.font,lines,step};
 }
}
function round(ctx,x,y,w,h,r){
 ctx.beginPath();
 if(ctx.roundRect)ctx.roundRect(x,y,w,h,r);
 else ctx.rect(x,y,w,h);
}
// Non-overlapping editorial variants. The text remains the exact source
// label/value/source strings; layout and hierarchy alone change. No invented
// charts, rankings, labels or factual illustrations.
function drawEditorialVariant(ctx,words,p,accent){
 const w=p.width,h=p.height,x=-w/2,y=-h/2,hero=p.variant==='hero';
 const pad=w*(hero?.055:.078),usable=w-2*pad;
 ctx.save();ctx.translate(p.x,p.y);ctx.rotate(p.angle);ctx.scale(p.scale,p.scale);
 try{
  ctx.globalAlpha=p.alpha*p.plate;
  const bg=ctx.createLinearGradient(x,y,x+w,y+h);
  if(hero){bg.addColorStop(0,'rgba(15,24,36,.90)');bg.addColorStop(1,'rgba(11,18,29,.76)');}
  else{bg.addColorStop(0,'rgba(17,30,43,.98)');bg.addColorStop(1,'rgba(12,21,32,.95)');}
  // Architectural square corners instead of a repeated floating UI card.
  ctx.fillStyle=bg;ctx.fillRect(x,y,w,h);
  ctx.fillStyle=accent;
  if(hero)ctx.fillRect(x+pad,y+h*.085,usable*.18*p.rule,Math.max(2,h*.009));
  else ctx.fillRect(x,y+h*.09,Math.max(3,w*.007),h*.82*p.rule);
  ctx.textAlign='left';ctx.textBaseline='top';
  function block(content,start,maxH,initial,weight,color,phase,family){
   if(!content||phase<=0)return;
   const f=fit(ctx,content,weight,initial,usable,maxH,family);
   ctx.font=f.font;ctx.fillStyle=color;ctx.globalAlpha=p.alpha*p.plate*phase;
   f.lines.forEach((row,i)=>ctx.fillText(row,x+pad,y+start+i*f.step+(1-phase)*h*.025,usable));
  }
  // Short quantities/dates get breathing room and a serif-led focal value;
  // long values wrap intact instead of abbreviating the underlying statement.
  block(words.label,h*(hero?.145:.125),h*.16,w*(hero?.043:.042),'650',hero?accent:'#b9cbdc',p.label);
  block(words.value,h*(hero?.315:.285),h*(hero?.43:.46),w*(hero?.125:.082),hero?'700':'800','#fff8ef',p.value,hero?'Georgia, serif':undefined);
  if(words.source&&p.source>0){
   ctx.globalAlpha=p.alpha*p.plate*p.source;
   ctx.fillStyle='rgba(155,178,199,.45)';ctx.fillRect(x+pad,y+h*.795,usable,h*.004);
   block(words.source,h*.83,h*.11,w*.027,'600','#c9d9e9',p.source);
  }
 }finally{ctx.restore();}
}
export function factCardBounds(c,t,fps,spec={}){
 const p=pose(c,t,fps,spec),co=Math.abs(Math.cos(p.angle)),si=Math.abs(Math.sin(p.angle));
 const w=p.scale*(p.width*co+p.height*si),h=p.scale*(p.height*co+p.width*si);
 return{x:(p.x-w/2)/p.W,y:(p.y-h/2)/p.H,width:w/p.W,height:h/p.H};
}
export function drawFactCard(ctx,c,t,fps,spec={}){
 const words=factCardText(c.text),p=pose(c,t,fps,spec);
 if(!words.value||p.plate*p.alpha<=.001)return;
 const w=p.width,h=p.height,x=-w/2,y=-h/2,inset=w*.072,ink='#f7fbff',mute='#c0ccdc';
 const accent=/^#[0-9a-f]{6}$/iu.test(c.color||'')?c.color:'#69e7ce';
 if(p.variant!=='editorial'){drawEditorialVariant(ctx,words,p,accent);return;}
 ctx.save();ctx.translate(p.x,p.y);ctx.rotate(p.angle);ctx.scale(p.scale,p.scale);
 ctx.globalAlpha=p.alpha*p.plate;
 const back=ctx.createLinearGradient(x,y,x+w,y+h);
 back.addColorStop(0,'rgba(11,21,34,.98)');back.addColorStop(1,'rgba(10,17,30,.92)');
 ctx.fillStyle=back;ctx.strokeStyle='rgba(166,193,222,.40)';ctx.lineWidth=Math.max(1,w*.0018);
 round(ctx,x,y,w,h,w*.021);ctx.fill();ctx.stroke();
 // Single accent line grows independently of the text hierarchy.
 ctx.fillStyle=accent;ctx.fillRect(x+inset,y+h*.12,w*.20*p.rule,h*.013);
 ctx.textAlign='left';ctx.textBaseline='top';
 function block(content,start,maxH,initial,weight,color,phase,usable=w-2*inset){
  if(!content||phase<=0)return;
  const f=fit(ctx,content,weight,initial,usable,maxH);
  ctx.font=f.font;ctx.fillStyle=color;ctx.globalAlpha=p.alpha*p.plate*phase;
  f.lines.forEach((row,i)=>ctx.fillText(row,x+inset,y+start+i*f.step+(1-phase)*h*.029,usable));
 }
 block(words.label,h*.205,h*.156,w*.037,'650',mute,p.label);
 block(words.value,h*.388,h*.368,w*(p.wide?.092:.107),'800',ink,p.value);
 if(words.source&&p.source>0){
  const source=fit(ctx,words.source,'600',w*.026,w-2*inset-w*.063,h*.102);
  ctx.font=source.font;
  const badgeW=Math.min(w-2*inset,Math.max(...source.lines.map(s=>ctx.measureText(s).width),0)+w*.048);
  const badgeY=y+h*.806+(1-p.source)*h*.019;
  ctx.globalAlpha=p.alpha*p.plate*p.source;
  ctx.fillStyle='#233249';round(ctx,x+inset,badgeY,badgeW,h*.131,h*.036);ctx.fill();
  ctx.fillStyle='#e0e9f5';
  source.lines.forEach((row,i)=>ctx.fillText(row,x+inset+w*.024,badgeY+(h*.131-source.lines.length*source.step)/2+i*source.step,badgeW-w*.045));
 }
 ctx.restore();
}
export function factCardAnchor(c,t,fps,spec={}){
 const p=pose(c,t,fps,spec);
 if(!factCardText(c.text).value||p.plate*p.alpha<.025)return null;
 const x=p.width*.44,y=-p.height*.36;
 return {x:(p.x+p.scale*(x*Math.cos(p.angle)-y*Math.sin(p.angle)))/p.W,
  y:(p.y+p.scale*(x*Math.sin(p.angle)+y*Math.cos(p.angle)))/p.H};
}
