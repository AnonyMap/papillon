"""Loopback object store for the document migration workflow."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.parse import urlsplit, parse_qs
import hashlib

def exercise(a, client, sql_one, eq, check):
    objects = {}
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args): pass
        def key(self):
            url = urlsplit(self.path)
            args = parse_qs(url.query)
            assert args["X-Amz-Credential"][0].startswith("example-key/")
            assert args["X-Amz-Algorithm"] == ["AWS4-HMAC-SHA256"] and args["X-Amz-Signature"]
            import hmac
            from urllib.parse import parse_qsl,quote,urlencode
            pairs = [(a,b) for a,b in parse_qsl(url.query) if a!="X-Amz-Signature"]
            query = urlencode(sorted(pairs),quote_via=quote,safe="~")
            scope=args["X-Amz-Credential"][0].split("/",1)[1]
            key=b"AWS4example-secret"
            for part in scope.split("/"):
                key=hmac.digest(key,part.encode(),"sha256")
            msg="\n".join([self.command,url.path,query,"host:"+self.headers["Host"]+"\n","host","UNSIGNED-PAYLOAD"])
            signed="\n".join(["AWS4-HMAC-SHA256",args["X-Amz-Date"][0],scope,hashlib.sha256(msg.encode()).hexdigest()])
            assert hmac.digest(key,signed.encode(),"sha256").hex()==args["X-Amz-Signature"][0]
            return url.path
        def do_GET(self):
            data = objects.get(self.key())
            if data is None: return self.send_error(404)
            self.send_response(200); self.end_headers(); self.wfile.write(data)
        def do_PUT(self):
            data = self.rfile.read(int(self.headers["Content-Length"]))
            key = self.key()
            assert key == "/bucket/documents/" + hashlib.sha256(data).hexdigest()
            objects[key] = data
            self.send_response(200); self.end_headers()

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        path = "/suite/api/documents/" + client.upload("old.txt", b"original")
        settings = {"s3.endpoint":f"http://127.0.0.1:{server.server_port}", "s3.access-key":"example-key",
                    "s3.secret-key":"example-secret", "s3.bucket":"bucket", "documents.storage":"s3"}
        assert a.cli("configure", "--unattended", *[item for k,v in settings.items() for item in ("--set", k+"="+v)]).returncode == 0
        assert a.cli("restart").returncode == 0
        eq("old inline bytes still readable", client.raw("GET", path)[1], b"original")
        body = b'--up\r\nContent-Disposition: form-data; name="file"; filename="next.txt"\r\n\r\nsecond\r\n--up--\r\n'
        eq("new version to S3", client("POST", path+"/versions", body, content_type="multipart/form-data; boundary=up")[0], 200)
        eq("S3 download", client.raw("GET", path)[1], b"second")
        result = a.cli("migrate-documents")
        check("move current and archived documents", result.returncode == 0, result.stderr)
        eq("metadata only", sql_one("select sum(length(bytes)) from (select bytes from pp_document union all select bytes from pp_document_version) d"), "0")
        eq("migration resumes", a.cli("migrate-documents").stdout.strip(), "Moved 0 document versions")
        eq("archive from S3", client.raw("GET", path+"/versions/1")[1], b"original")
        key = next(k for k,v in objects.items() if v == b"second")
        objects[key] = b"broken"
        check("corrupt download refused", client.raw("GET", path)[0] >= 400)
        objects[key] = b"second"
        assert a.cli("migrate-documents", "--to-database").returncode == 0
        assert a.cli("configure", "--unattended", "--set", "documents.storage=database").returncode == 0
        server.shutdown()
        eq("restored without S3", client.raw("GET", path)[1], b"second")
