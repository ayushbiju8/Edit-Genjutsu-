"""Smoke the local stdio MCP bridge against a disposable Rust service."""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=17881
with tempfile.TemporaryDirectory(prefix="eg-mcp-") as d:
 env=dict(os.environ,EG_PORT=str(PORT),EG_DATA=d,EG_ALLOW_MCP="1")
 binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
 app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
 bridge=None
 try:
  for _ in range(60):
   try:urllib.request.urlopen(f"http://127.0.0.1:{PORT}/api/session").close();break
   except OSError:time.sleep(.1)
  bridge=subprocess.Popen([binary,"--mcp"],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
  def rpc(n,method,params):
   bridge.stdin.write(json.dumps({"jsonrpc":"2.0","id":n,"method":method,"params":params})+"\n");bridge.stdin.flush()
   out=json.loads(bridge.stdout.readline());assert out["id"]==n;return out["result"]
  def call(n,name,args):
   res=rpc(n,"tools/call",{"name":name,"arguments":args})
   if res.get("isError"):return res
   return res["structuredContent"]
  init=rpc(1,"initialize",{"protocolVersion":"2025-11-25","clientInfo":{"name":"test","version":"1"},"capabilities":{}})
  assert init["serverInfo"]["name"]=="edit-genjutsu"
  assert len(rpc(2,"tools/list",{})["tools"])==6
  state=call(3,"read_project",{});p=state["project"]
  clip={"id":"demo","track":"Graphics","start":0,"duration":2,"text":"MCP demo","style":"stamp","color":"#bdec55","motion":"pop","source_in":0,"volume":1,"x":0,"y":0,"scale":1}
  result=call(4,"edit_project",{"revision":p["revision"],"worker":"Motion","command":{"op":"add","clip":clip}})
  assert result["revision"]==p["revision"]+1
  state=call(5,"read_project",{});assert state["project"]["clips"][0]["text"]=="MCP demo" and state["events"][-1]["worker"]=="Motion"
  fail=call(6,"edit_project",{"revision":p["revision"],"worker":"Motion","command":{"op":"remove","id":"demo"}});assert fail["isError"]
  result=call(7,"refine_edit",{"project_id":state["project_id"],"revision":state["project"]["revision"],"brief":"Use drift motion","provider":"local","clip_id":"demo"});assert result["started"]
  for n in range(8,108):
   state=call(n,"read_project",{})
   if not state["running"]:break
   time.sleep(.05)
  assert not state["running"] and state["project"]["clips"][0]["motion"]=="drift",state
  assert any(e["phase"]=="committed" and e["target"]=="demo" and e["worker"]=="Motion" for e in state["events"])
  result=call(108,"request_export",{"revision":state["project"]["revision"]});assert result["requested"]
  assert call(109,"read_project",{})["events"][-1]["phase"]=="export_requested"
  print("PASS: stdio MCP handshake, list tools, scoped read/commit, stale-revision rejection, real timeline refinement and export request event")
 finally:
  if bridge:bridge.terminate();bridge.wait(timeout=10)
  app.terminate();app.wait(timeout=10)
