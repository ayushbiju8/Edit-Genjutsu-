// Timeline geometry is independent of rendering and editing persistence.
// All edit calculations use integer project frames; pixels are only input/output.
const bounded=(x,lo,hi)=>Math.max(lo,Math.min(hi,x));
export const toFrame=(seconds,fps)=>Math.round(seconds*fps);
export const zoomFactor=level=>2**(bounded(Math.round(level),0,8)/2);
export function frameAtPixel(pixel,width,totalFrames){
    return bounded(Math.round(pixel/Math.max(1,width)*totalFrames),0,Math.max(0,totalFrames-1));
}
export function rulerSteps(totalFrames,fps,width){
    const pxPerFrame=width/Math.max(1,totalFrames);
    const choices=[1,2,3,5,6,10,12,15,20,24,25,30,...[1,2,3,5,10,15,20,30,45,60,120].map(s=>fps*s)];
    const steps=[...new Set(choices)].filter(n=>n<=totalFrames).sort((a,b)=>a-b);
    const major=steps.find(n=>n*pxPerFrame>=68)||steps.at(-1)||1;
    const minor=steps.filter(n=>n<major&&major%n===0&&n*pxPerFrame>=8).at(0)||major;
    return {major,minor};
}
export function frameLabel(frame,fps){
    if(frame%fps===0)return `${frame/fps}s`;
    const seconds=Math.floor(frame/fps);
    return [Math.floor(seconds/60),seconds%60,frame%fps].map(n=>String(n).padStart(2,'0')).join(':');
}
export function clipFrames(clip,fps){
    const start=toFrame(clip.start,fps);
    const end=toFrame(clip.start+clip.duration,fps);
    return {start,end:Math.max(start+1,end)};
}
export function snapFrames(project,clipId,playhead){
    const total=toFrame(project.duration,project.fps);
    const points=new Set([0,total,toFrame(playhead,project.fps)]);
    for(const c of project.clips)if(c.id!==clipId){
        const {start,end}=clipFrames(c,project.fps);points.add(start);points.add(end);
    }
    return [...points].filter(v=>Number.isInteger(v)&&v>=0&&v<=total).sort((a,b)=>a-b);
}
// Trim is deliberately inward only, matching the backend's source/keyframe-safe trim.
// Move snaps either edge without changing length. Magnetic snapping never changes
// the mandatory integer-frame grid and is evaluated only against real boundaries.
export function dragClipFrames({start,end,delta,edge='',total,points=[],threshold=0}){
    delta=Math.round(delta);const length=end-start;
    let a=start,b=end,best=null;
    if(edge==='left')a=bounded(start+delta,start,end-1);
    else if(edge==='right')b=bounded(end+delta,start+1,end);
    else{a=bounded(start+delta,0,total-length);b=a+length;}
    if(threshold>0){
        const consider=(target,edgeFrame,shift,na,nb)=>{
            const distance=Math.abs(shift);
            if(distance>threshold+1e-6||na<0||nb>total||na>=nb)return;
            if(edge==='left'&&(na<start||nb!==end))return;
            if(edge==='right'&&(nb>end||na!==start))return;
            if(!best||distance<best.distance)best={a:na,b:nb,distance,target,edgeFrame};
        };
        for(const target of points){
            if(edge!=='right')consider(target,'start',target-a,target,edge==='left'?b:target+length);
            if(edge!=='left')consider(target,'end',target-b,edge==='right'?a:target-length,target);
        }
    }
    return {start:best?.a??a,end:best?.b??b,snap:best?.target??null};
}

export class TimelineNavigator {
    constructor({scroll,area,labels,ruler,guide,slider,zoomIn,zoomOut,fit,readout,snapButton,onGeometry,onManual,onSeek,getTime,isDragging}){
        Object.assign(this,{scroll,area,labels,ruler,guide,slider,zoomIn,zoomOut,fit,readout,snapButton,onGeometry,onManual,onSeek,getTime,isDragging});
        this.level=0;this.magnetic=true;this.project=null;this.rulerKey='';this.lastLeft=scroll.scrollLeft;this.expectedLeft=null;
        slider.oninput=()=>this.setZoom(Number(slider.value));
        zoomIn.onclick=()=>this.setZoom(this.level+1);
        zoomOut.onclick=()=>this.setZoom(this.level-1);
        fit.onclick=()=>this.setZoom(0);
        snapButton.onclick=()=>{this.magnetic=!this.magnetic;this.syncToolbar()};
        this.scroll.addEventListener('scroll',()=>{
            const left=this.scroll.scrollLeft,changed=Math.abs(left-this.lastLeft)>.5;
            if(changed&&!(this.expectedLeft!==null&&Math.abs(left-this.expectedLeft)<1.1))this.onManual();
            this.lastLeft=left;this.expectedLeft=null;this.onGeometry();
        },{passive:true});
        this.scroll.addEventListener('wheel',e=>{
            if(e.ctrlKey||e.metaKey){
                e.preventDefault();
                const delta=e.deltaY||e.deltaX;if(delta)this.setZoom(this.level+(delta<0?1:-1),e.clientX);
            }else if(e.shiftKey&&Math.abs(e.deltaY)>Math.abs(e.deltaX)){
                e.preventDefault();this.onManual();this.scrollBy(e.deltaY);
            }
        },{passive:false});
        this.observer=new ResizeObserver(()=>{if(this.project)this.configure(this.project);});
        this.observer.observe(scroll);this.syncToolbar();
    }
    get total(){return this.project?toFrame(this.project.duration,this.project.fps):1}
    get width(){return this.area.getBoundingClientRect().width}
    get pixelsPerFrame(){return this.width/Math.max(1,this.total)}
    worldX(clientX){return clientX-this.area.getBoundingClientRect().left}
    timeAt(clientX){return frameAtPixel(this.worldX(clientX),this.width,this.total)/this.project.fps}
    visibleBounds(){
        const rect=this.scroll.getBoundingClientRect();
        const left=Math.max(rect.left,this.labels.getBoundingClientRect().right);
        return [left,rect.left+this.scroll.clientWidth];
    }
    configure(project){
        this.project=project;
        const fit=Math.max(1,this.scroll.clientWidth-this.labels.offsetWidth);
        const width=Math.max(1,Math.round(fit*zoomFactor(this.level)));
        const key=[project.duration,project.fps,width].join(':');
        if(this.area.style.width!==width+'px')this.area.style.width=width+'px';
        if(this.rulerKey!==key||!this.ruler.children.length){
            this.rulerKey=key;this.ruler.replaceChildren();
            const {major,minor}=rulerSteps(this.total,project.fps,width);
            const f=document.createDocumentFragment();
            for(let frame=0;frame<this.total;frame+=major){
                const tick=document.createElement('span');
                tick.style.left=`${100*frame/this.total}%`;
                tick.dataset.frame=String(frame);tick.textContent=frameLabel(frame,project.fps);f.append(tick);
            }
            this.ruler.append(f);
            this.area.style.setProperty('--minor-grid',`${width*minor/this.total}px`);
            this.area.style.setProperty('--major-grid',`${width*major/this.total}px`);
        }
        this.syncToolbar();this.onGeometry();
    }
    syncToolbar(){
        this.slider.value=String(this.level);
        this.readout.value=Math.round(100*zoomFactor(this.level))+'%';
        this.readout.textContent=this.readout.value;
        this.zoomIn.disabled=this.level===8;this.zoomOut.disabled=this.level===0;
        this.snapButton.setAttribute('aria-pressed',String(this.magnetic));
        this.snapButton.title=this.magnetic?'Snap to clip boundaries and playhead (frame grid always on)':'Magnetic snap off (frame grid always on)';
    }
    scrollTo(left){
        this.scroll.scrollLeft=bounded(left,0,Math.max(0,this.scroll.scrollWidth-this.scroll.clientWidth));
        this.expectedLeft=this.scroll.scrollLeft;
        this.onGeometry();
    }
    scrollBy(delta){this.scrollTo(this.scroll.scrollLeft+delta)}
    setZoom(level,clientX=null){
        if(!this.project||this.isDragging())return;
        level=bounded(Math.round(level),0,8);if(level===this.level)return;
        this.onManual();
        const [l,r]=this.visibleBounds();
        const old=this.area.getBoundingClientRect();
        const playheadX=old.left+this.getTime()/this.project.duration*old.width;
        const anchor=clientX!=null?bounded(clientX,l,r):playheadX>=l&&playheadX<=r?playheadX:(l+r)/2;
        const fraction=bounded((anchor-old.left)/Math.max(1,old.width),0,1);
        this.level=level;this.configure(this.project);
        const next=this.area.getBoundingClientRect();
        this.scrollTo(this.scroll.scrollLeft+next.left+next.width*fraction-anchor);
    }
    reset(){
        this.level=0;this.rulerKey='';this.scrollTo(0);this.hideGuide();this.syncToolbar();
    }
    reveal(time){
        if(!this.project||this.level===0)return;
        const [l,r]=this.visibleBounds();
        const x=this.area.getBoundingClientRect().left+time/this.project.duration*this.width;
        const padding=Math.min(36,Math.max(0,(r-l)*.1));
        if(x<l+padding)this.scrollBy(x-l-padding);
        else if(x>r-padding)this.scrollBy(x-r+padding);
    }
    center(time){
        if(!this.project)return;
        const [l,r]=this.visibleBounds(),x=this.area.getBoundingClientRect().left+time/this.project.duration*this.width;
        this.scrollBy(x-(l+r)/2);
    }
    dragScroll(clientX){
        if(this.level===0)return false;
        const [l,r]=this.visibleBounds(),zone=24;
        let speed=0;
        if(clientX<l+zone)speed=-Math.min(22,(l+zone-clientX)*.62);
        else if(clientX>r-zone)speed=Math.min(22,(clientX-r+zone)*.62);
        if(!speed)return false;
        const before=this.scroll.scrollLeft;this.scrollBy(speed);
        return Math.abs(this.scroll.scrollLeft-before)>.25;
    }
    showGuide(frame){
        if(frame===null||frame===undefined){this.hideGuide();return}
        this.guide.style.left=`${100*frame/this.total}%`;this.guide.hidden=false;
    }
    hideGuide(){this.guide.hidden=true}
}
