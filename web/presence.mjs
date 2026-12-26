// Presence is a view of real committed edits, never an independent edit simulator.
// It owns a bounded queue per worker and only draws cursors on existing targets.
const VISUAL = new Set(['Scenes','Media','Graphics','Captions']);
const RETAIN_MS = 2300;
const STEP_MS = 145;
const MAX_PENDING = 12;

import {frameContains} from "./motion.mjs";
export {frameContains};
export function visibleClipAnchor(clip, viewport, labels, panel, index=0, count=9) {
    const l=Math.max(clip.left,viewport.left,labels.right,panel.left);
    const r=Math.min(clip.right,viewport.right,panel.right);
    const t=Math.max(clip.top,viewport.top,panel.top);
    const b=Math.min(clip.bottom,viewport.bottom,panel.bottom);
    if(r-l<2||b-t<2)return null;
    // A deterministic slot within the actual visible target keeps simultaneous
    // edits to one clip distinguishable without inventing pointer destinations.
    const f=.2+.6*index/Math.max(1,count-1);
    return {x:l+(r-l)*f-panel.left, y:t+(b-t)*.55-panel.top};
}
export function canvasPoint(point, box, panel, canvasWidth, canvasHeight) {
    if(!point||point.x<0||point.x>1||point.y<0||point.y>1)return null;
    const scale=Math.min(box.width/canvasWidth,box.height/canvasHeight);
    if(!(scale>0))return null;
    const w=canvasWidth*scale,h=canvasHeight*scale;
    return {x:box.left+(box.width-w)/2+w*point.x-panel.left,y:box.top+(box.height-h)/2+h*point.y-panel.top};
}

export class WorkerPresence {
    constructor({roles,timelineLayer,previewLayer,timelineScroll,trackLabels,canvas,locate,resolvePreview}) {
        Object.assign(this,{roles,timelineLayer,previewLayer,timelineScroll,trackLabels,canvas,locate,resolvePreview});
        this.workers=new Map();
        this.lastSeq=0;
        this.project=null;
        this.rendered=null;
        this.requested=null;
        this.timelineScroll.addEventListener('scroll',()=>this.refreshTimeline(),{passive:true});
        this.resizeObserver=new ResizeObserver(()=>{this.refreshTimeline();this.refreshPreview()});
        this.resizeObserver.observe(this.timelineLayer);
        this.resizeObserver.observe(this.previewLayer);
    }
    reset() {
        for(const w of this.workers.values()){
            clearTimeout(w.queueTimer);
            clearTimeout(w.expireTimer);
            w.timeline?.remove();
            w.preview?.remove();
        }
        this.workers.clear();
        this.lastSeq=0;
        this.rendered=null;
        this.requested=null;
        this.project=null;
    }
    updateProject(p) {
        this.project=p;
        if(this.rendered && this.rendered.p!==p)this.rendered=null;
        this.refreshTimeline();
        this.refreshPreview();
    }
    requestedFrame(p,t){
        this.requested={p,t};
        this.refreshPreview();
    }
    accept(e) {
        if(e.seq<=this.lastSeq)return;
        this.lastSeq=e.seq;
        if(e.phase!=='committed'||!this.roles[e.worker]||!e.target||!this.clip(e.target))return;
        let w=this.workers.get(e.worker);
        if(!w){
            w={name:e.worker,slot:Object.keys(this.roles).indexOf(e.worker),pending:[],timeline:null,preview:null,current:null,queueTimer:null,expireTimer:null};
            this.workers.set(e.worker,w);
        }
        if(!w.queueTimer){
            this.activate(w,e);
            this.schedule(w);
        }else{
            // A lagged/background tab never replays a long stale edit history.
            // Preserve the newest genuine targets with a fixed memory bound.
            w.pending.push(e);
            if(w.pending.length>MAX_PENDING)w.pending.shift();
        }
    }
    schedule(w) {
        w.queueTimer=setTimeout(()=>{
            w.queueTimer=null;
            while(w.pending.length){
                const next=w.pending.shift();
                if(this.clip(next.target)){this.activate(w,next);this.schedule(w);break}
            }
        },STEP_MS);
    }
    activate(w,e) {
        w.current=e;
        clearTimeout(w.expireTimer);
        w.expireTimer=setTimeout(()=>{
            w.current=null;
            this.hide(w.timeline);
            this.hide(w.preview);
            this.clearTargetHighlight(w);
        },RETAIN_MS);
        this.drawTimeline(w,true);
        this.drawPreview(w,true);
    }
    clip(id) {return this.project?.clips.find(c=>c.id===id)}
    ensure(w,kind) {
        if(w[kind])return w[kind];
        const el=document.createElement('div');
        el.className='agent-cursor';
        el.dataset.worker=w.name;
        el.dataset.surface=kind;
        el.dataset.visible='false';
        el.style.setProperty('--w',this.roles[w.name]);
        el.setAttribute('aria-hidden','true');
        el.innerHTML='<svg class="agent-pointer" viewBox="0 0 20 26"><path d="M1.5 1.5 L18.5 12.3 L10.4 14.2 L6.2 24 Z"/></svg><span class="agent-label"></span>';
        el.querySelector('span').textContent=w.name;
        const layer=kind==='timeline'?this.timelineLayer:this.previewLayer;
        layer.append(el);w[kind]=el;
        return el;
    }
    hide(el) {
        if(!el)return;
        el.dataset.visible='false';
        el.classList.remove('arriving');
    }
    place(w,kind,point,highlight=false,instant=false) {
        if(!point){
            this.hide(w[kind]);
            return;
        }
        const el=this.ensure(w,kind);
        const wasVisible=el.dataset.visible==='true';
        const layer=kind==='timeline'?this.timelineLayer:this.previewLayer;
        el.dataset.target=w.current.target;
        el.dataset.seq=w.current.seq;
        el.dataset.track=w.current.track||this.clip(w.current.target)?.track||'';
        el.title=w.current.message||'Committed edit';
        el.classList.toggle('flip',point.x+100>layer.clientWidth);
        el.classList.toggle('above',point.y+26>layer.clientHeight);
        const x=Math.round(point.x*10)/10,y=Math.round(point.y*10)/10;
        // Starting at the genuine target avoids a fictional initial cursor path.
        // Subsequent visible commits interpolate actual target-to-target movement.
        if(!wasVisible||instant){el.style.transition='none';el.style.transform=`translate3d(${x}px,${y}px,0)`;void el.offsetWidth;el.style.transition=''}
        else el.style.transform=`translate3d(${x}px,${y}px,0)`;
        el.dataset.x=x;
        el.dataset.y=y;
        el.dataset.visible='true';
        if(highlight){
            el.classList.remove('arriving');void el.offsetWidth;el.classList.add('arriving');
        }
    }
    clearTargetHighlight(w) {
        if(w.highlightEl){
            const el=w.highlightEl;
            // Avoid removing another worker's newer highlight on this target.
            if(el.dataset.highlightWorker===w.name){delete el.dataset.highlightWorker;el.classList.remove('worker-edit')}
        }
        w.highlightEl=null;
    }
    drawTimeline(w,highlight=false,instant=false) {
        if(!w.current||!this.clip(w.current.target)){this.hide(w.timeline);this.clearTargetHighlight(w);return}
        const item=this.locate(w.current.target);
        if(!item){this.hide(w.timeline);return}
        const p=visibleClipAnchor(item.getBoundingClientRect(),this.timelineScroll.getBoundingClientRect(),this.trackLabels.getBoundingClientRect(),this.timelineLayer.getBoundingClientRect(),w.slot,Object.keys(this.roles).length);
        this.place(w,'timeline',p,highlight,instant);
        if(w.highlightEl!==item){this.clearTargetHighlight(w);highlight=true}
        if(highlight&&p){
            item.style.setProperty('--edit-worker',this.roles[w.name]);
            item.dataset.highlightWorker=w.name;
            item.classList.add('worker-edit');
            w.highlightEl=item;
        }
    }
    invalidatePreview() {
        this.rendered=null;
        this.refreshPreview();
    }
    renderedFrame(p,t) {
        if(this.project!==p||!Number.isFinite(t)){this.invalidatePreview();return}
        this.rendered={p,t};
        this.refreshPreview();
    }
    drawPreview(w,highlight=false) {
        const c=w.current&&this.clip(w.current.target),r=this.rendered;
        const wanted=this.requested;
        if(!c||!r||r.p!==this.project||!VISUAL.has(c.track)||!frameContains(c,r.t)||!wanted||wanted.p!==r.p||!frameContains(c,wanted.t)){this.hide(w.preview);return}
        const sceneAt=t=>r.p.clips.filter(v=>v.track==='Scenes'&&frameContains(v,t)).at(-1)?.id;
        if(sceneAt(r.t)!==sceneAt(wanted.t)){this.hide(w.preview);return}
        const point=this.resolvePreview(c,r.p,r.t);
        const xy=canvasPoint(point,this.canvas.getBoundingClientRect(),this.previewLayer.getBoundingClientRect(),this.canvas.width,this.canvas.height);
        this.place(w,'preview',xy,highlight);
    }
    refreshTimeline(){for(const w of this.workers.values())this.drawTimeline(w,false,true)}
    refreshPreview(){for(const w of this.workers.values())this.drawPreview(w)}
}
