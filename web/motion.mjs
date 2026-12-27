// Pure frame-relative motion evaluation, shared by Canvas preview and offline frame capture.
export const LINEAR=[1/3,1/3,2/3,2/3];
export const CURVES={linear:LINEAR,ease_out:[.16,.7,.35,1],ease_in:[.6,0,.8,.4],ease_in_out:[.33,0,.67,1]};
export const LIMITS={x:[-2160,2160,1],y:[-3840,3840,1],scale:[.1,4,.01],rotation:[-360,360,1],opacity:[0,1,.01],crop_focus_x:[0,1,.01],crop_focus_y:[0,1,.01],crop_zoom:[1,1.18,.01]};
export const clamp=(v,min,max)=>Math.max(min,Math.min(max,v));
// Treat sub-microsecond floating-point noise as the same timeline boundary.
// Half-open clips still exclude their end, so adjacent clips do not overlap.
export const CLIP_TIME_EPS=1e-7;
export function frameContains(clip,t){
 return !!clip&&Number.isFinite(t)&&t>=clip.start-CLIP_TIME_EPS&&t<clip.start+clip.duration-CLIP_TIME_EPS;
}
const cubic=(b,c,t)=>3*(1-t)**2*t*b+3*(1-t)*t*t*c+t*t*t;
export function bezier(curve,x){if(x<=0)return 0;if(x>=1)return 1;let lo=0,hi=1;for(let i=0;i<36;i++){const m=(lo+hi)/2;if(cubic(curve[0],curve[2],m)<x)lo=m;else hi=m}return cubic(curve[1],curve[3],(lo+hi)/2)}
export const CROP_PROPERTIES=Object.freeze(['crop_focus_x','crop_focus_y','crop_zoom']);
export const isCropProperty=prop=>CROP_PROPERTIES.includes(prop);
export function baseValue(c,prop){if(isCropProperty(prop))return c.effects?.[prop]??(prop==='crop_zoom'?1:.5);return c[prop]??(['scale','opacity'].includes(prop)?1:0)}
export const localFrame=(c,t,fps=30)=>Math.round((t-c.start)*fps*1e6)/1e6;
export function keysFor(c,prop){return (c.keyframes||[]).filter(k=>k.property===prop).sort((a,b)=>a.frame-b.frame)}
export function sampleProperty(c,prop,frame,fallback=baseValue(c,prop)){const p=keysFor(c,prop);if(!p.length)return fallback;if(p[0].frame>0)p.unshift({frame:0,value:baseValue(c,prop),curve:LINEAR});if(frame<=p[0].frame)return p[0].value;for(let i=1;i<p.length;i++){if(frame<=p[i].frame){const a=p[i-1],b=p[i],u=(frame-a.frame)/(b.frame-a.frame);return a.value+(b.value-a.value)*bezier(a.curve||LINEAR,u)}}return p.at(-1).value}
export function motion(c,t,fps=30){const elapsed=t-c.start+(c.motion_offset||0),e=1-(1-clamp(elapsed/.55,0,1))**3;const local=localFrame(c,t,fps);const x=baseValue(c,'x'),y=baseValue(c,'y'),s=baseValue(c,'scale'),a=baseValue(c,'opacity');return{x:sampleProperty(c,'x',local,x),y:sampleProperty(c,'y',local,y+(c.motion==='rise'?(1-e)*100:c.motion==='drift'?Math.sin(elapsed*1.9)*16:0)),s:sampleProperty(c,'scale',local,s*(c.motion==='pop'?.7+.3*e:1)),alpha:sampleProperty(c,'opacity',local,a*(c.motion==='none'?1:e)),rotation:sampleProperty(c,'rotation',local,baseValue(c,'rotation'))*Math.PI/180}}
