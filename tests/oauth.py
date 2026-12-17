"""A loopback provider and resource server, independent of Papillon's OAuth client."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread, Event
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import parse_qs, urlsplit
from email.parser import BytesParser
from email.policy import default
from base64 import urlsafe_b64encode
import hashlib, json

def exercise(client, other, eq, check, sql, Screen):
    grants, uploads = [], []
    pending, resume = Event(), Event()
    exporting, released = Event(), Event()
    released.set()
    class Provider(BaseHTTPRequestHandler):
        def log_message(self, *args): pass
        def do_POST(self):
            data = self.rfile.read(int(self.headers["Content-Length"]))
            if self.path in ("/broken", "/proxy", "/empty", "/text"):
                self.send_response(204 if self.path == "/empty" else 200)
                self.send_header("Content-Type", {"/proxy":"text/html", "/text":"text/plain"}.get(self.path,"application/problem+json"))
                self.end_headers()
                self.wfile.write({"/broken":b'{"missing":', "/proxy":b"<html>gateway</html>", "/empty":b"", "/text":b"hello"}[self.path])
                return
            if self.path == "/token":
                assert self.headers["Authorization"] == "Basic YXBwOnByaXZhdGU="
                form = parse_qs(data.decode())
                grant = form["grant_type"][0]
                if grant == "client_credentials": assert form["scope"] == ["read write"]
                elif grant == "authorization_code":
                    assert form["code"] == ["test-code"]
                    assert form["redirect_uri"] == query["redirect_uri"]
                    digest = hashlib.sha256(form["code_verifier"][0].encode()).digest()
                    assert urlsafe_b64encode(digest).decode().rstrip("=") == query["code_challenge"][0]
                else: assert grant == "refresh_token" and form["refresh_token"] == ["refresh"]
                if grant == "refresh_token" and not resume.is_set():
                    pending.set()
                    assert resume.wait(12)
                grants.append(grant)
                response = {"token_type":"Bearer","access_token":"access-"+grant,"refresh_token":"refresh","expires_in":300}
            else:
                assert self.path == "/submit"
                assert self.headers["Authorization"] == "Bearer access-"+grants[-1]
                msg = BytesParser(policy=default).parsebytes(b'Content-Type: '+self.headers["Content-Type"].encode()+b'\r\n\r\n'+data)
                self.server.types = [p.get_content_type() for p in msg.iter_parts()]
                uploads.append([(p.get_param("name",header="content-disposition"),p.get_filename(),p.get_payload(decode=True)) for p in msg.iter_parts()])
                if not released.is_set():
                    exporting.set()
                    assert released.wait(12)
                response = {"received":True}
            self.send_response(200); self.end_headers(); self.wfile.write(json.dumps(response).encode())

    with ThreadingHTTPServer(("127.0.0.1",0),Provider) as server:
        Thread(target=server.serve_forever,daemon=True).start()
        url = "http://127.0.0.1:%d" % server.server_port
        studio, oauth = "/suite/api/studio/objects", "/suite/api/oauth"
        app = client("POST","/suite/api/studio/apps", {"name":"OAuth Demo","prefix":"OA"})[1]["uuid"]
        def make(**k):
            c,r = client("POST",studio,{"app":app,**k})
            assert c==200,r
            return r["uuid"]
        cs = make(kind="connectedSystem",name="OA Service",baseUrl=url)
        system = studio+"/"+cs
        def configure(version,mode):
            secrets = {"clientId":"app","clientSecret":"private","tokenUrl":url+"/token","authorizationUrl":url+"/authorize","scope":"read write"}
            c,r = client("PUT",system,{"version":version,"config":{"authType":mode},"secrets":secrets})
            assert c==200,r
        configure(1,"OAuthClientCredentials")
        check("client secret masked", "private" not in json.dumps(client("GET",system)[1]))
        integration = studio+"/"+make(kind="integration",name="OA_Submit",connectedSystem=cs)
        data = b'\0\xff\r\nfile'
        doc = client.upload("note.bin",data)
        config = {"method":"POST","relativePath":"submit","contentType":"multipart/form-data","parts":[
            {"name":"note","value":"café"},{"name":"file","value":{"$expr":'todocument("'+doc+'")'}}]}
        c,r = client("PUT",integration,{"version":1,"config":config})
        assert c==200,r
        def run(who=client):
            c,r = who("POST",integration+"/run",{"inputs":{}})
            return c==200 and r["value"]["success"],r
        def hook(name, title):
            src = f'''a!localVariables(local!msg:"pending", {{
                a!buttonWidget(label:"Try",saveInto:rule!{name}(onError:a!save(local!msg,fv!error.title))),
                a!textField(label:"Result",value:local!msg)}})'''
            form = Screen(client,kind="preview",expression=src)
            code,result = form.send("Try")
            check(title+" runs onError",code == 200 and title in form.text(),result)
        bad = make(kind="integration",name="OA_BadAddress")
        c,r = client("PUT",studio+"/"+bad,{"version":1,"config":{"method":"GET","url":"file:///invalid"}})
        assert c==200,r
        hook("OA_BadAddress","Invalid integration address")
        response = studio+"/"+make(kind="integration", name="OA_Response")
        for version, (path, mime, convert, expected) in enumerate([
                ("broken", "text/plain", True, False), ("proxy", "application/json", True, False),
                ("empty", "application/json", True, True), ("text", "text/plain", True, True),
                ("broken", "application/json", False, True)], 1):
            cfg = dict(method="POST", url=url+"/"+path, body="{}", contentType=mime, automaticallyConvert=convert)
            c,r = client("PUT",response,dict(version=version,config=cfg))
            assert c==200,r
            c,r = client("POST",response+"/run",{"inputs":{}})
            assert c==200,r
            eq("response conversion "+path,r["value"]["success"],expected)
            if not expected: hook("OA_Response","Invalid response")
        ok,r = run()
        check("OAuth client credentials",ok,r)
        eq("multipart binary and UTF-8 round trip",uploads,[[("note",None,"café".encode()),("file","note.bin",data)]])
        check("cached credentials",run()[0] and grants==["client_credentials"])
        def body(version, expr):
            c,r = client("PUT",integration,{"version":version,"config":dict(config,parts=[],body={"$expr":expr})})
            assert c==200,r
        body(2,'{a!httpFormPart("note","text/csv","café"),a!httpFormPart(name:"file",contentType:"image/png",value:todocument("'+doc+'"))}')
        check("expression multipart request",run()[0])
        eq("computed parts preserve order and bytes",uploads[-1],uploads[0])
        eq("computed part types",server.types,["text/csv","image/png"])
        count = len(uploads)
        body(3,'a!httpFormPart("x","text/plain" & char(10) & "X: bad","x")')
        ok,r = run()
        check("invalid part header returns a failure without sending",not ok and r.get("value",{}).get("success") is False and len(uploads)==count,r)
        hook("OA_Submit","multipart request")
        body(4,'a!httpFormPart("note","text/plain","ok")')
        configure(2,"OAuthAuthorizationCode")
        ok,r = run()
        check("missing consent returns a failure",not ok and r.get("value",{}).get("success") is False,r)
        hook("OA_Submit","OAuth token")
        c,r = client("POST",oauth+"/"+cs,{})
        assert c==200,r
        query = parse_qs(urlsplit(r["url"]).query)
        callback = oauth+"/callback?code=test-code&state="+query["state"][0]
        check("another session cannot finish",other.raw("GET",callback)[0]>=400)
        eq("authorization callback",client.raw("GET",callback)[0],200)
        check("callback is single use",client.raw("GET",callback)[0]>=400)
        ok,r = run()
        check("user access token",ok,r)
        assert sql("update pp_oauth set expires=now()")
        with ThreadPoolExecutor(2) as pool:
            first = pool.submit(run)
            try:
                assert pending.wait(8)
                second = pool.submit(run)
                check("a slow provider holds no token row lock",sql("select 1 from pp_oauth for update nowait"))
            finally:
                resume.set()
            check("refresh on expiry",first.result()[0] and second.result()[0] and grants==["client_credentials","authorization_code","refresh_token"],grants)
        eq("account lists an active connection",client("GET",oauth)[1][0]["connected"],True)
        pending.clear()
        resume.clear()
        assert sql("update pp_oauth set expires=now()")
        with ThreadPoolExecutor(2) as pool:
            inflight = pool.submit(run)
            try:
                assert pending.wait(8)
                disconnect = pool.submit(client,"DELETE",oauth+"/"+cs)
                eq("disconnect",disconnect.result(timeout=5)[0],200)
            finally:
                resume.set()
            check("a pending refresh cannot restore a disconnected grant",not inflight.result()[0])
        check("disconnect removes the grant",not run()[0])
        eq("account reports disconnected",client("GET",oauth)[1][0]["connected"],False)
        # A CSV export replays a grid in REPEATABLE READ. Disconnect while the
        # first call is in flight. The next expression must see the disconnect.
        c,r = client("POST",oauth+"/"+cs,{})
        assert c==200,r
        query = parse_qs(urlsplit(r["url"]).query)
        eq("reconnect for export",client.raw("GET",oauth+"/callback?code=test-code&state="+query["state"][0])[0],200)
        source = make(kind="rule",name="OA_List",params=[dict(name="pagingInfo",type="Variant")],
            expression='todatasubset({a!map(id:1,title:if(rule!OA_Submit().success,tostring(rule!OA_Submit().success),"failed"))},ri!pagingInfo)')
        catalog = make(kind="recordType",name="OA Catalog",sourceRule=source)
        count = len(uploads)
        released.clear()
        with ThreadPoolExecutor(2) as pool:
            export = pool.submit(client.raw,"GET",f"/suite/api/records/{catalog}/export")
            try:
                assert exporting.wait(8), export.result() if export.done() else "Export did not reach provider"
                eq("disconnect during export",other("DELETE",oauth+"/"+cs,{})[0],200)
            finally:
                released.set()
            code, body, _ = export.result()
            check("export observes disconnect before next call",code == 200 and body.decode("utf-8-sig").splitlines() == ['"ID","Title"', '"1","No"'], (code,body[:200]))
            eq("no second upload from an old snapshot",len(uploads)-count,1)
        eq("edit token endpoint",client("PUT",system,{"version":3,"secrets":{"tokenUrl":url+"/new"}})[0],200)
        check("endpoint change clears old client secret","clientSecret" not in client("GET",system)[1]["environment"])
        server.shutdown()
