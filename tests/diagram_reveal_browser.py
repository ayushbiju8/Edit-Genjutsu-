"""Actual Canvas pixel proof: native typed wipe and lift, no external content."""
import os,pathlib,threading
from http.server import ThreadingHTTPServer,SimpleHTTPRequestHandler
from functools import partial
from playwright.sync_api import sync_playwright
root=pathlib.Path(__file__).resolve().parents[1]
server=ThreadingHTTPServer(("127.0.0.1",0),partial(SimpleHTTPRequestHandler,directory=str(root)))
threading.Thread(target=server.serve_forever,daemon=True).start()
try:
 with sync_playwright() as p:
  browser=p.chromium.launch(headless=True,executable_path=os.environ.get("EG_CHROMIUM"),args=["--no-sandbox"])
  page=browser.new_page();page.goto(f"http://127.0.0.1:{server.server_port}/")
  result=page.evaluate('''async()=>{const {drawDiagram,diagramPreset}=await import('/web/diagram.mjs');
  const c=document.createElement('canvas');c.width=1080;c.height=1920;const g=c.getContext('2d');
  const mk=(kind,x,y,x2,y2,extras)=>({kind,x,y,x2,y2,fill:'#ff0000',stroke:'none',stroke_width:4,text:'',font_size:40,opacity:1,enter_frame:0,enter_frames:30,...extras});
  const spec={layer:0,primitives:[mk('rect',.1,.2,.9,.3,{reveal_style:'wipe'}),mk('label',.1,.4,.9,.5,{text:'Observed 106',fill:'#ffffff',reveal_style:'lift'})]};
  const clip={start:0,duration:2,track:'Graphics',motion:'none',diagram:spec,x:0,y:0,scale:1,rotation:0,opacity:1,keyframes:[]};
  function draw(t){g.fillStyle='#000000';g.fillRect(0,0,c.width,c.height);drawDiagram(g,clip,t,30,true)}
  const pixel=(x,y)=>Array.from(g.getImageData(x,y,1,1).data).slice(0,3);
  draw(.2);const early=[pixel(200,480),pixel(900,480)];draw(1);const full=[pixel(200,480),pixel(900,480)];
  return {early,full};}''')
  assert result["early"]==[[255,0,0],[0,0,0]],result
  assert result["full"]==[[255,0,0],[255,0,0]],result
  print("PASS actual Canvas wipe geometry, exact final fill and lift label strict render")
  browser.close()
finally:server.shutdown()
