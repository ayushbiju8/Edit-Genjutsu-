// Original, deterministic native Canvas celebration overlays. These are
// authored Graphics clips, not baked footage or model-generated imagery.
import {motion,clamp,frameContains} from './motion.mjs';
export const CELEBRATION_STYLES=Object.freeze({
 celebrate_balloons:'Floating balloons',
 celebrate_confetti:'Edge confetti',
 celebrate_glow:'Warm edge glow',
 celebrate_sticker:'Cake sticker',
 celebrate_sparkle:'Twinkling sparkles'
});
export const celebrationStyle=c=>c?.track==='Graphics'&&!c.graphic&&!c.diagram&&Object.hasOwn(CELEBRATION_STYLES,c.style);
const TAU=Math.PI*2, mix=(a,b,t)=>a+(b-a)*t;
const smooth=x=>{x=clamp(x,0,1);return x*x*(3-2*x)};
function hash(s){let h=2166136261;for(const ch of String(s)){h^=ch.charCodeAt(0);h=Math.imul(h,16777619)}return h>>>0}
function rng(seed){return ()=>{seed=(seed+0x6D2B79F5)|0;let z=seed;z=Math.imul(z^(z>>>15),1|z);z^=z+Math.imul(z^(z>>>7),61|z);return ((z^(z>>>14))>>>0)/4294967296}}
function color(value){return /^#[0-9a-f]{6}$/i.test(value||'')?value:'#f6c96f'}
function hexMix(a,b,t){a=color(a);b=color(b);return '#'+[1,3,5].map(i=>Math.round(mix(parseInt(a.slice(i,i+2),16),parseInt(b.slice(i,i+2),16),t)).toString(16).padStart(2,'0')).join('')}
function rgba(c,a){c=color(c);return `rgba(${parseInt(c.slice(1,3),16)},${parseInt(c.slice(3,5),16)},${parseInt(c.slice(5,7),16)},${clamp(a,0,1)})`}

// Pure geometry used by both actual painter and worker cursor resolution.
// At default motion / position / scale, the central rectangle x=.22–.78,
// y=.20–.75 is never painted by these overlays. User transforms may move it.
export function celebrationState(c,t,fps=30,spec={}){
 if(!celebrationStyle(c)||!frameContains(c,t))return null;
 const W=spec.canvasW||1080,H=spec.canvasH||1920,S=Math.min(W,H);
 const elapsed=Math.max(0,t-c.start),age=elapsed+(c.motion_offset||0),m=motion(c,t,fps);
 // Authored opacity keys already define entry/exit exactly; do not apply a
 // second procedural opacity ramp. Unkeyed clips receive a short soft fade.
 const explicit=(c.keyframes||[]).some(k=>k.property==='opacity');
 const fade=Math.min(.42,c.duration*.24);
 const envelope=explicit?1:smooth(elapsed/Math.max(fade,1/fps))*smooth((c.duration-elapsed)/Math.max(fade,1/fps));
 const alpha=clamp(m.alpha*envelope,0,1);
 const rand=rng(hash(c.id+':'+c.style)),accent=color(c.color);
 const palette=[hexMix(accent,'#fff1cb',.35),'#eab5c4','#e5bc80','#b9b4e5','#f6e1af',hexMix(accent,'#ebf2e7',.55)];
 const items=[];let anchor;
 if(c.style==='celebrate_balloons'){
  // Three modest balloons per side, staggered clusters and drawn strings.
  for(const side of [-1,1])for(let i=0;i<3;i++){
   const phase=rand()*TAU,rx=S*mix(.030,.041,rand()),ry=rx*1.24;
   const x=(side<0?(.063+i*.035):(.937-i*.035))*W+Math.sin(age*1.52+phase)*S*.008;
   const y=(.082+i*.048)*H+Math.sin(age*1.19+phase)*S*.012;
   const drop=S*(.120+i*.01),sway=Math.sin(age*1.8+phase)*S*.022;
   items.push({kind:'balloon',x,y,rx,ry,drop,sway,phase,color:palette[(i+(side>0?2:0))%palette.length],alpha:.90});
  }
  anchor={x:items[0].x,y:items[0].y};
 }else if(c.style==='celebrate_confetti'){
  for(let i=0;i<26;i++){
   const r1=rand(),r2=rand(),r3=rand(),r4=rand(),r5=rand(),side=i%2===0?1:-1,top=i<10;
   const life=(r2+age*(.15+r4*.08))%1;
   const x=top?W*(.07+.86*r1)+Math.sin(age*1.8+r3*TAU)*S*.012
      :W*(side<0?.045+.075*r1:.955-.075*r1)+Math.sin(age*1.6+r3*TAU)*S*.012;
   const y=top?H*(.025+.128*life):H*(.035+.93*life);
   const size=S*mix(.0045,.010,r5),alpha=.30+.48*Math.sin(Math.PI*life);
   items.push({kind:'confetti',x,y,size,angle:r3*TAU+age*(side*.8+r4),shape:i%3,color:palette[i%palette.length],alpha});
  }
  anchor={x:items[0].x,y:items[0].y};
 }else if(c.style==='celebrate_glow'){
  for(const [nx,ny,i] of [[.018,.08,0],[.982,.13,1],[.025,.86,2],[.975,.93,3]]){
   const phase=rand()*TAU;
   items.push({kind:'glow',x:nx*W,y:ny*H,r:S*(.145+.012*Math.sin(age*.9+phase)),color:i%2?accent:'#f6c988',alpha:.12+.045*Math.sin(age*1.25+phase)});
  }
  anchor={x:items[0].x+S*.045,y:items[0].y};
 }else if(c.style==='celebrate_sticker'){
  const x=W-S*.108,y=H*.76+Math.sin(age*1.65)*S*.006;
  const text=Array.from(String(c.text||'').replace(/\s+/g,' ').trim()).slice(0,24).join('');
  items.push({kind:'sticker',x,y,w:S*.180,h:S*(text ? .144 : .12),text,color:accent,phase:age,alpha:.96});
  anchor={x,y};
 }else{
  for(let i=0;i<13;i++){
   const r=rand(),p=rand()*TAU,j=rand(),top=i<5,side=i%2;
   const x=top?W*(.07+.86*r):W*(side?.92+.035*r:.045+.035*r);
   const y=top?H*(.035+.12*j):H*(.10+.80*j);
   const tw=.5+.5*Math.sin(age*2.6+p);
   items.push({kind:'sparkle',x:x+Math.sin(age*1.4+p)*S*.006,y:y+Math.cos(age*1.2+p)*S*.006,r:S*(.007+.008*tw),alpha:.18+.70*tw,color:i%3===0?accent:'#fff2bd'});
  }
  anchor={x:items[0].x,y:items[0].y};
 }
 return {W,H,S,alpha,anchor,m,items};
}
export function celebrationAnchor(c,t,fps,spec){
 const s=celebrationState(c,t,fps,spec);
 if(!s||s.alpha<.025)return null;
 // Actual anchor is the affine-transform origin, so it follows x/y motion
 // and remains exact under scale/rotation around this point.
 const x=(s.anchor.x+s.m.x)/s.W,y=(s.anchor.y+s.m.y)/s.H;
 return x>=0&&x<=1&&y>=0&&y<=1?{x,y}:null;
}
function balloon(ctx,p){
 const {x,y,rx,ry,drop,sway}=p,base=p.color;
 // Draw translucent curved string and knot, then the soft-lit ellipse.
 ctx.strokeStyle=rgba(hexMix(base,'#fef4dc',.60),.86);ctx.lineWidth=Math.max(1.5,rx*.04);ctx.lineCap='round';
 ctx.beginPath();ctx.moveTo(x,y+ry*.92);ctx.bezierCurveTo(x+sway*.8,y+ry+drop*.28,x-sway*.72,y+ry+drop*.67,x+sway*.4,y+ry+drop);ctx.stroke();
 ctx.fillStyle=hexMix(base,'#a56f79',.22);ctx.beginPath();ctx.moveTo(x,y+ry*.91);ctx.lineTo(x-rx*.12,y+ry*1.07);ctx.lineTo(x+rx*.12,y+ry*1.07);ctx.closePath();ctx.fill();
 const grad=ctx.createRadialGradient(x-rx*.33,y-ry*.38,rx*.08,x,y,ry*1.12);
 grad.addColorStop(0,hexMix(base,'#ffffff',.76));grad.addColorStop(.55,base);grad.addColorStop(1,hexMix(base,'#764b63',.27));
 ctx.fillStyle=grad;ctx.beginPath();ctx.ellipse(x,y,rx,ry,-.08,0,TAU);ctx.fill();
 ctx.strokeStyle=rgba('#fff7ec',.30);ctx.lineWidth=1.6;ctx.stroke();
 ctx.fillStyle=rgba('#fffef8',.55);ctx.beginPath();ctx.ellipse(x-rx*.33,y-ry*.35,rx*.12,ry*.25,-.45,0,TAU);ctx.fill();
}
function confetti(ctx,p){
 ctx.translate(p.x,p.y);ctx.rotate(p.angle);ctx.fillStyle=p.color;ctx.strokeStyle=p.color;
 if(p.shape===0){ctx.fillRect(-p.size*.42,-p.size,p.size*.84,p.size*2)}
 else if(p.shape===1){ctx.beginPath();ctx.arc(0,0,p.size*.58,0,TAU);ctx.fill()}
 else{ctx.lineWidth=p.size*.48;ctx.lineCap='round';ctx.beginPath();ctx.moveTo(-p.size*.8,-p.size*.5);ctx.quadraticCurveTo(p.size*.65,-p.size*.9,p.size*.7,p.size*.6);ctx.stroke()}
}
function sparkle(ctx,p){
 const {x,y,r}=p;ctx.fillStyle=p.color;
 ctx.beginPath();ctx.moveTo(x,y-r);ctx.quadraticCurveTo(x+r*.18,y-r*.16,x+r,y);ctx.quadraticCurveTo(x+r*.17,y+r*.16,x,y+r);ctx.quadraticCurveTo(x-r*.18,y+r*.16,x-r,y);ctx.quadraticCurveTo(x-r*.18,y-r*.18,x,y-r);ctx.fill();
 ctx.fillStyle=rgba('#ffffff',.7);ctx.beginPath();ctx.arc(x,y,r*.18,0,TAU);ctx.fill();
}
function glow(ctx,p){
 const g=ctx.createRadialGradient(p.x,p.y,0,p.x,p.y,p.r);
 g.addColorStop(0,rgba(p.color,.90));g.addColorStop(.38,rgba(p.color,.58));g.addColorStop(1,rgba(p.color,0));
 ctx.fillStyle=g;ctx.fillRect(p.x-p.r,p.y-p.r,p.r*2,p.r*2);
}
function sticker(ctx,p){
 const {x,y,w,h,text}=p;ctx.translate(x,y);
 // A small self-contained frosted vector cake with candle and warm badge.
 const grad=ctx.createLinearGradient(-w/2,-h/2,w/2,h/2);
 grad.addColorStop(0,'#fff3de');grad.addColorStop(1,hexMix(p.color,'#fffaf1',.78));
 ctx.shadowColor='rgba(32,14,26,.28)';ctx.shadowBlur=8;ctx.shadowOffsetY=4;
 ctx.fillStyle=grad;ctx.beginPath();ctx.roundRect(-w/2,-h/2,w,h,w*.18);ctx.fill();
 ctx.shadowColor='transparent';ctx.strokeStyle=rgba('#ffffff',.85);ctx.lineWidth=2;ctx.stroke();
 const cy=text?-h*.10:0,bw=w*.40,bh=h*.25;
 ctx.fillStyle='#c98173';ctx.beginPath();ctx.roundRect(-bw/2,cy-bh*.12,bw,bh,bh*.16);ctx.fill();
 ctx.fillStyle='#f0b0be';ctx.beginPath();ctx.roundRect(-bw/2,cy-bh*.22,bw,bh*.40,bh*.12);ctx.fill();
 ctx.fillStyle='#8b655e';ctx.fillRect(-bw*.65,cy+bh*1.05,bw*1.3,bh*.08);
 // One softly flickering candle on the actual cake illustration.
 const candleY=cy-bh*.23;
 ctx.fillStyle=hexMix(p.color,'#ffffff',.22);ctx.fillRect(-bw*.045,candleY-bh*.90,bw*.09,bh*.92);
 const flameH=bh*(.37+.06*Math.sin(p.phase*5));
 ctx.fillStyle='#f6af48';ctx.beginPath();ctx.ellipse(Math.sin(p.phase*4)*1.5,candleY-bh*.95-flameH*.45,bw*.055,flameH*.58,.10,0,TAU);ctx.fill();
 if(text){
  let fs=w*.135;ctx.font=`800 ${fs}px system-ui,sans-serif`;ctx.textAlign='center';ctx.textBaseline='middle';
  while(ctx.measureText(text).width>w*.83&&fs>w*.080){fs-=1;ctx.font=`800 ${fs}px system-ui,sans-serif`}
  ctx.fillStyle='#65454d';ctx.fillText(text,0,h*.36,w*.87);
 }
}
export function drawCelebration(ctx,c,t,fps,spec){
 const s=celebrationState(c,t,fps,spec);if(!s||s.alpha<.002)return;
 ctx.save();
 try{
  const {x,y}=s.anchor;
  ctx.translate(x+s.m.x,y+s.m.y);ctx.rotate(s.m.rotation);ctx.scale(s.m.s,s.m.s);ctx.translate(-x,-y);
  for(const p of s.items){ctx.save();try{
   ctx.globalAlpha=s.alpha*p.alpha;
   if(p.kind==='balloon')balloon(ctx,p);
   else if(p.kind==='confetti')confetti(ctx,p);
   else if(p.kind==='glow')glow(ctx,p);
   else if(p.kind==='sticker')sticker(ctx,p);
   else sparkle(ctx,p);
  }finally{ctx.restore()}}
 }finally{ctx.restore()}
}

const $=id=>document.getElementById(id);
export function installCelebrationInspector(){
 const label=document.createElement('label');label.id='celebrationField';label.hidden=true;label.append(document.createTextNode('Graphics style '));
 const select=document.createElement('select');select.id='celebrationStyle';
 select.add(new Option('Standard graphic','standard'));for(const [id,title]of Object.entries(CELEBRATION_STYLES))select.add(new Option(title,id));
 label.append(select);$('clipColor').parentElement.before(label);
}
export function syncCelebrationInspector(c,locked){
 const panel=$('celebrationField'),select=$('celebrationStyle');if(!panel||!select)return;
 panel.hidden=c?.track!=='Graphics'||!!c.graphic||!!c.diagram;
 select.disabled=locked||panel.hidden;
 select.value=celebrationStyle(c)?c.style:'standard';
}
export function applyCelebrationStyle(c,next){
 if(c?.track!=='Graphics'||c.graphic||c.diagram)return;
 const style=$('celebrationStyle')?.value;
 if(Object.hasOwn(CELEBRATION_STYLES,style)){
  next.style=style;
  // Celebration uses native vector artwork, not unrelated typography.
  next.typography=null;
 }else if(celebrationStyle(c))next.style='stamp';
}
