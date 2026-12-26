// Explicit native full-bleed scene presentation. A legacy scene returns the
// same layout object, so all previous render coordinates and drawing order stay.
import {motion,clamp} from './motion.mjs';
import {drawTypography,DEFAULT_TYPOGRAPHY} from './typography.mjs';

export const presentationMode=scene=>['cinema','clean'].includes(scene?.presentation)?scene.presentation:'legacy';
export function presentationLayout(scene,legacy,project){
 if(project?.width===1920&&project?.height===1080){
  const mode=presentationMode(scene),top=scene?.layout==='hero',left=scene?.layout==='poster';
  return {...legacy,fullBleed:true,showTitle:mode==='cinema',shade:top?'top':'bottom',canvasW:1920,canvasH:1080,
   titleX:left?120:960,titleY:top?220:738,align:left?'left':'center',size:90,lines:2,width:Math.min(left?1500:1640,1920-240),
   mediaY:540,mediaScale:1,graphicY:704,captionY:916
  };
 }
 const mode=presentationMode(scene);
 if(mode==='legacy')return legacy;
 const top=scene?.layout==='hero',left=scene?.layout==='poster';
 return {...legacy,fullBleed:true,showTitle:mode==='cinema',shade:top?'top':'bottom',
   titleX:left?90:540,titleY:top?285:1260,align:left?'left':'center',size:100,lines:3,width:900,
   mediaY:960,mediaScale:1
 };
}
// The renderer and actual worker target both use this geometry. For full-screen
// media the center is always in source content, even with contain fit.
export function mediaGeometry(spec,clip=null){
 const inset=clip?.effects?.inset,W=spec.canvasW||1080,H=spec.canvasH||1920;
 if(inset)return{x:(inset.x+inset.width/2)*W,y:(inset.y+inset.height/2)*H,width:inset.width*W,height:inset.height*H,scale:1,tilt:0,frame:false,anchorX:0,anchorY:0};
 if(spec.fullBleed)return{x:W/2,y:H/2,width:W,height:H,scale:1,tilt:0,frame:false,anchorX:0,anchorY:0};
 return{x:540,y:spec.mediaY,width:746,height:600,scale:spec.mediaScale,tilt:-.035,frame:true,anchorX:215,anchorY:-35};
}
export function cinemaMatte(scene){
 return scene?.style==='paper'?'#171419':'#090b10';
}
export function drawCinemaBackdrop(ctx,scene,spec={}){
 ctx.fillStyle=cinemaMatte(scene);ctx.fillRect(0,0,spec.canvasW||1080,spec.canvasH||1920);
}
function rgba(accent,alpha){
 const s=/^#[0-9a-f]{6}$/i.test(accent||'')?accent:'#bdec55';
 return `rgba(${parseInt(s.slice(1,3),16)},${parseInt(s.slice(3,5),16)},${parseInt(s.slice(5,7),16)},${alpha})`;
}
// Original bounded abstract visual for a procedural Media clip. It is not
// footage; there is no paper/frame/card template or external texture.
export function drawCinemaShape(ctx,c,t,fps,accent,scene,spec){
 const m=motion(c,t,fps),g=mediaGeometry(spec),phase=(t-c.start+(c.motion_offset||0))*.34;
 ctx.save();
 try{
  ctx.translate(g.x+m.x,g.y+m.y);ctx.scale(m.s*g.scale,m.s*g.scale);
  ctx.rotate(g.tilt+m.rotation);ctx.globalAlpha=m.alpha;
  const grad=ctx.createLinearGradient(-g.width/2,-g.height/2,g.width/2,g.height/2);
  grad.addColorStop(0,cinemaMatte(scene));grad.addColorStop(.58,'#171729');grad.addColorStop(1,'#080a0e');
  ctx.fillStyle=grad;ctx.fillRect(-g.width/2,-g.height/2,g.width,g.height);
  const glow=ctx.createRadialGradient(-130,-190,0,-130,-190,740);
  glow.addColorStop(0,rgba(accent,.23));glow.addColorStop(1,rgba(accent,0));
  ctx.fillStyle=glow;ctx.fillRect(-g.width/2,-g.height/2,g.width,g.height);
  ctx.lineWidth=3;ctx.strokeStyle=rgba(accent,.35);ctx.fillStyle=rgba(accent,.20);
  ctx.lineCap='round';ctx.lineJoin='round';ctx.rotate(.03*Math.sin(phase));
  if(c.style==='steps'){
   for(let i=0;i<6;i++){
    const x=-420+i*136,y=260-i*88,h=260+i*66;
    ctx.fillStyle=rgba(accent,.10+i*.036);ctx.fillRect(x,y-h,96,h);
    ctx.strokeStyle=rgba(accent,.45);ctx.beginPath();ctx.moveTo(x,y-h);ctx.lineTo(x+96,y-h);ctx.stroke();
   }
  }else if(c.style==='cards'){
   for(let i=0;i<4;i++){ctx.save();ctx.translate(-210+i*140,(-1)**i*90-80);ctx.rotate((i-1.5)*.12+phase*.04);
    ctx.fillStyle=rgba(accent,.07+i*.045);ctx.strokeStyle=rgba(accent,.3);
    ctx.beginPath();ctx.roundRect(-122,-205,244,410,22);ctx.fill();ctx.stroke();ctx.restore();}
  }else if(c.style==='spark'){
   for(let i=0;i<18;i++){const a=i*Math.PI/9+phase;ctx.beginPath();ctx.moveTo(Math.cos(a)*110,Math.sin(a)*110-100);ctx.lineTo(Math.cos(a)*385,Math.sin(a)*385-100);ctx.stroke();}
   ctx.fillStyle=rgba(accent,.68);ctx.beginPath();ctx.arc(0,-100,29,0,Math.PI*2);ctx.fill();
  }else{
   for(let i=0;i<6;i++){const r=110+i*70;ctx.beginPath();ctx.ellipse(0,-120,r,r*.73,phase*.25+i*.13,0,Math.PI*2);ctx.strokeStyle=rgba(accent,.13+i*.04);ctx.stroke()}
   ctx.fillStyle=rgba(accent,.82);ctx.beginPath();ctx.arc(Math.cos(phase)*350,Math.sin(phase)*255-120,18,0,Math.PI*2);ctx.fill();
  }
 }finally{ctx.restore()}
}
export function drawCinemaHeadline(ctx,scene,t,fps,spec,strict){
 if(!scene||!spec.showTitle||!scene.text?.trim())return;
 const h=motion(scene,t,fps),top=spec.shade==='top';
 // A soft directional scrim is deliberately limited to the title zone; the
 // clean mode uses no scrim at all. Actual imported source remains edge-to-edge.
 ctx.save();
 try{
  ctx.globalAlpha=clamp(h.alpha,0,1);
  const w=spec.canvasW||1080,h0=spec.canvasH||1920,upper=spec.canvasH?470:850,lower=spec.canvasH?470:860;
  const shade=ctx.createLinearGradient(0,top?0:lower,0,top?upper:h0);
  if(top){
   shade.addColorStop(0,'rgba(0,0,0,.76)');shade.addColorStop(.55,'rgba(0,0,0,.53)');shade.addColorStop(1,'rgba(0,0,0,0)');
   ctx.fillStyle=shade;ctx.fillRect(0,0,w,upper);
  }else{
   shade.addColorStop(0,'rgba(0,0,0,0)');shade.addColorStop(.36,'rgba(0,0,0,.42)');shade.addColorStop(.68,'rgba(0,0,0,.72)');shade.addColorStop(1,'rgba(0,0,0,.82)');
   ctx.fillStyle=shade;ctx.fillRect(0,lower,w,h0-lower);
  }
  ctx.translate(spec.titleX+h.x,spec.titleY+h.y);ctx.rotate(h.rotation);ctx.scale(h.s,h.s);ctx.translate(-spec.titleX,-spec.titleY);
  const title=scene.typography?scene:{...scene,typography:{...DEFAULT_TYPOGRAPHY,font:'sans',size:spec.size,weight:800,align:spec.align,color:'#fff7ec',plate:false,shadow:true,max_lines:3,enter:'none',enter_frames:0,exit:'none',exit_frames:0,stagger:0}};
  drawTypography(ctx,title,t,fps,spec,spec.titleX,spec.titleY,strict);
 }finally{ctx.restore()}
}
const $=id=>document.getElementById(id);
const hints={
 legacy:'Framed editorial template, with the traditional header and footer.',
 cinema:'Full-bleed source; actual headline over a directional scrim. Layout places the title, Media fit chooses crop or contain. Default frame border is legacy-only.',
 clean:'Full-bleed source only. No automatic title, branding, footer, timestamp or scrim. Explicit captions and graphics still render.'
};
function updateHint(){const value=$('scenePresentation').value;$('presentationHint').textContent=hints[value]||hints.legacy}
export function installPresentationInspector(){
 const row=document.createElement('div');row.id='presentationField';row.hidden=true;
 const label=document.createElement('label');label.textContent='Presentation';
 const select=document.createElement('select');select.id='scenePresentation';select.setAttribute('aria-label','Scene presentation');
 for(const [v,name]of [['legacy','Legacy / framed'],['cinema','Cinema / headline'],['clean','Clean / footage only']])select.add(new Option(name,v));
 label.append(select);row.append(label);
 const hint=document.createElement('small');hint.id='presentationHint';hint.className='effect-help';row.append(hint);
 $('layoutField').before(row);select.onchange=updateHint;updateHint();
}
export function syncPresentationInspector(c,locked){
 const field=$('presentationField');if(!field)return;
 field.hidden=c?.track!=='Scenes';$('scenePresentation').disabled=locked||field.hidden;
 if(!field.hidden){$('scenePresentation').value=presentationMode(c);updateHint()}
}
export function readPresentation(){const x=$('scenePresentation').value;if(!['legacy','cinema','clean'].includes(x))throw Error('Choose a supported scene presentation');return x}
