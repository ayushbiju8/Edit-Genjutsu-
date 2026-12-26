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
 const width=Math.min(W*.86,H*(wide?1.36:.72)),height=width*(wide?.325:.39);
 const [plate,rule,label,value,source]=envelope(c,t,fps);
 return {W,H,width,height,wide,x:W*.5+m.x,y:H*(wide?.70:.68)+m.y+(1-plate)*height*.077,
  angle:m.rotation,scale:m.s,alpha:m.alpha,plate,rule,label,value,source};
}
// Fit actual glyphs without eliding, reformatting or interpreting factual data.
// Canvas maxWidth is only an emergency guard against font metric rounding.
function fit(ctx,text,weight,size,w,h){
 const words=text.split(/\s+/u), cp=s=>Array.from(s);
 for(let z=Math.floor(size);z>=1;z=Math.max(1,Math.floor(z*.91))){
  ctx.font=`${weight} ${z}px system-ui, sans-serif`;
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
export function drawFactCard(ctx,c,t,fps,spec={}){
 const words=factCardText(c.text),p=pose(c,t,fps,spec);
 if(!words.value||p.plate*p.alpha<=.001)return;
 const w=p.width,h=p.height,x=-w/2,y=-h/2,inset=w*.072,ink='#f7fbff',mute='#c0ccdc';
 const accent=/^#[0-9a-f]{6}$/iu.test(c.color||'')?c.color:'#69e7ce';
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
