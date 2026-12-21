"""Loopback object store for the document migration workflow."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from concurrent.futures import ThreadPoolExecutor
from threading import Event, Thread
import time
from urllib.parse import urlsplit, parse_qs
import hashlib

def exercise(a, prod, client, sql_one, psql, eq, check):
    marker = "/bucket/documents/.papillon-environment"
    def etag(data): return '"' + hashlib.sha256(data).hexdigest() + '"'
    competing = []
    objects, blocked = {}, set()
    written, release = Event(), Event()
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
            headers = args["X-Amz-SignedHeaders"][0]
            expected = "host;if-match" if "If-Match" in self.headers else "host;if-none-match"
            assert headers == (expected if url.path==marker and self.command=="PUT" else "host")
            canonical = "".join(f"{h}:{self.headers[h]}\n" for h in headers.split(";"))
            msg="\n".join([self.command,url.path,query,canonical,headers,"UNSIGNED-PAYLOAD"])
            signed="\n".join(["AWS4-HMAC-SHA256",args["X-Amz-Date"][0],scope,hashlib.sha256(msg.encode()).hexdigest()])
            assert hmac.digest(key,signed.encode(),"sha256").hex()==args["X-Amz-Signature"][0]
            return url.path
        def do_DELETE(self):
            key = self.key()
            if key in blocked: return self.send_error(503)
            del objects[key]
            self.send_response(204); self.end_headers()
        def do_GET(self):
            key = self.key()
            if key == "/bucket/":
                args = parse_qs(urlsplit(self.path).query)
                assert args["list-type"] == ["2"] and args["prefix"] == ["documents/"]
                token = args.get("continuation-token", [""])[0]
                keys = sorted(k for k in objects if k > token)
                page = keys[:3]
                xml = '<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
                xml += ''.join(f'<Contents><Key>{k[8:]}</Key></Contents>' for k in page)
                if len(keys) > len(page):
                    xml += f'<IsTruncated>true</IsTruncated><NextContinuationToken>{page[-1]}</NextContinuationToken>'
                else: xml += '<IsTruncated>false</IsTruncated>'
                self.send_response(200); self.end_headers()
                self.wfile.write((xml+'</ListBucketResult>').encode())
                return
            if key in blocked: return self.send_error(503)
            data = objects.get(key)
            if data is None: return self.send_error(404)
            self.send_response(200)
            self.send_header("ETag", etag(data))
            self.end_headers()
            self.wfile.write(data)
        def do_PUT(self):
            data = self.rfile.read(int(self.headers["Content-Length"]))
            key = self.key()
            if key == marker:
                if competing: objects[key] = competing.pop()
                if "If-Match" in self.headers:
                    if key not in objects or self.headers["If-Match"] != etag(objects[key]): return self.send_error(412)
                else:
                    assert self.headers["If-None-Match"] == "*"
                    if key in objects: return self.send_error(412)
            else:
                assert key == "/bucket/documents/" + hashlib.sha256(data).hexdigest()
            objects[key] = data
            if data == b"in flight":
                written.set()
                assert release.wait(15)
            self.send_response(200); self.end_headers()

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        path = "/suite/api/documents/" + client.upload("old.txt", b"original")
        env = "98c0e688-48af-42f8-a58b-761edb7ce19d"
        settings = {"s3.environment-id":env, "s3.endpoint":f"http://127.0.0.1:{server.server_port}", "s3.access-key":"example-key",
                    "s3.secret-key":"example-secret", "s3.bucket":"bucket", "documents.storage":"s3"}
        assert a.cli("configure", "--unattended", *[item for k,v in settings.items() for item in ("--set", k+"="+v)]).returncode == 0
        assert prod.cli("configure", "--unattended", *[item for k,v in settings.items() for item in ("--set", k+"="+v)]).returncode == 0
        assert a.cli("restart").returncode == 0
        check("dry run cannot claim an empty bucket",a.cli("documents","sweep","--dry-run").returncode != 0 and not objects)
        competing.append(b"another environment")
        check("conditional claim loses to another writer",a.cli("migrate-documents").returncode != 0 and objects == {marker:b"another environment"})
        objects.clear()
        eq("old inline bytes still readable", client.raw("GET", path)[1], b"original")
        body = b'--up\r\nContent-Disposition: form-data; name="file"; filename="next.txt"\r\n\r\nsecond\r\n--up--\r\n'
        eq("new version to S3", client("POST", path+"/versions", body, content_type="multipart/form-data; boundary=up")[0], 200)
        owner = objects[marker]
        db_id = sql_one("select value #>> '{}' from pp_setting where key='document-environment'")
        eq("first writer marks the bucket", owner.decode(), f"papillon:{db_id}:{env}")
        eq("S3 download", client.raw("GET", path)[1], b"second")
        result = a.cli("migrate-documents")
        check("move current and archived documents", result.returncode == 0, result.stderr)
        eq("metadata only", sql_one("select sum(length(bytes)) from (select bytes from pp_document union all select bytes from pp_document_version) d"), "0")
        del objects[marker]
        eq("adopt an unmarked legacy bucket with only known documents", a.cli("migrate-documents").returncode,0)
        eq("same marker on retry",objects.get(marker),owner)
        eq("migration resumes", a.cli("migrate-documents").stdout.strip(), "Moved 0 document versions")
        eq("archive from S3", client.raw("GET", path+"/versions/1")[1], b"original")
        key = next(k for k,v in objects.items() if v == b"second")
        old = client.upload("gone.txt", b"unreferenced")
        duplicate = client.upload("also.txt", b"second")
        sql_one(f"delete from pp_document where id in ('{old}','{duplicate}')")
        orphan = next(k for k,v in objects.items() if v == b"unreferenced")
        objects["/bucket/documents/notes.txt"] = b"outside"
        objects["/bucket/other/" + "0"*64] = b"outside"
        before = objects.copy()
        check("second environment cannot sweep",prod.cli("documents","sweep").returncode != 0 and objects == before)
        check("second environment cannot claim or write",prod.cli("migrate-documents").returncode != 0 and objects == before)
        # A restored database carries the same pp_setting, but its node has a fresh UUID.
        assert psql(f"update pp_setting set value=to_jsonb('{db_id}'::uuid) where key='document-environment'", "prod").returncode == 0
        clone = {"PAPILLON_S3_ENVIRONMENT_ID":"86e32010-5448-4712-9cd1-819758e49cc5"}
        for args in [("documents","sweep","--dry-run"), ("documents","sweep"), ("migrate-documents","--adopt")]:
            check("clone refused: "+" ".join(args), prod.cli(*args, **clone).returncode != 0 and objects == before)
        check("no database-only fallback", prod.cli("documents","sweep", PAPILLON_S3_ENVIRONMENT_ID="").returncode != 0 and objects == before)
        blocked.add(marker)
        check("marker read failure stops sweep",a.cli("documents","sweep").returncode != 0 and objects == before)
        blocked.clear()
        del objects[marker]
        check("no sweep without a marker",a.cli("documents","sweep").returncode != 0 and orphan in objects and marker not in objects)
        check("uploads work without claiming a populated bucket",client.upload("another.txt", b"second") and marker not in objects)
        check("no adoption with unknown files",a.cli("migrate-documents").returncode != 0 and marker not in objects)
        check("adoption cannot run in reverse",a.cli("migrate-documents","--to-database","--adopt").returncode != 0 and marker not in objects)
        listed = a.cli("migrate-documents","--adopt")
        check("adoption lists unknown files and waits for --yes",listed.returncode != 0 and orphan[8:] in listed.stdout and "--yes" in listed.stderr and marker not in objects, listed.stdout+listed.stderr)
        check("explicit adoption keeps orphan until sweep",a.cli("migrate-documents","--adopt","--yes").returncode == 0 and objects == before)
        legacy = f"papillon:{db_id}".encode()
        objects[marker] = legacy
        check("database-only marker cannot authorize sweep",a.cli("documents","sweep").returncode != 0 and orphan in objects)
        check("upgrade requires explicit adoption",a.cli("migrate-documents").returncode != 0 and objects[marker] == legacy)
        competing.append(b"concurrent change")
        check("upgrade loses to concurrent marker change",a.cli("migrate-documents","--adopt","--yes").returncode != 0 and objects[marker] == b"concurrent change")
        objects[marker] = legacy
        check("upgrade matching legacy marker", a.cli("migrate-documents","--adopt","--yes").returncode == 0 and objects == before)
        objects[marker] = owner + b"extra"
        check("cannot adopt a damaged marker",a.cli("migrate-documents","--adopt").returncode != 0 and objects[marker] == owner+b"extra")
        check("no sweep with a damaged marker",a.cli("documents","sweep").returncode != 0 and orphan in objects)
        objects[marker] = owner
        preview = a.cli("documents","sweep","--dry-run")
        check("preview finds only orphan and keeps all files", preview.returncode == 0 and orphan[8:] in preview.stdout
              and "1 unreferenced" in preview.stdout and objects == before, preview.stderr+preview.stdout)
        blocked.add(orphan)
        fail = a.cli("documents","sweep")
        check("S3 delete failure reported without signing URL", fail.returncode != 0 and "503" in fail.stderr and "X-Amz" not in fail.stderr, fail.stderr)
        blocked.clear()
        result = a.cli("documents","sweep")
        del before[orphan]
        check("sweep preserves shared files, history and unrelated keys", result.returncode == 0 and objects == before, result.stderr)
        eq("repeat sweep is empty", a.cli("documents","sweep").stdout.strip(), "0 unreferenced objects")
        eq("archived bytes after sweep", client.raw("GET", path+"/versions/1")[1], b"original")
        with ThreadPoolExecutor(2) as pool:
            upload = pool.submit(client.upload, "writing.txt", b"in flight")
            assert written.wait(5)
            sweep = pool.submit(a.cli, "documents", "sweep")
            try:
                for _ in range(100):
                    if sql_one("select count(*) from pg_locks where locktype='advisory' and not granted") != "0": break
                    if sweep.done(): break
                    time.sleep(.05)
                check("sweep waits for uncommitted metadata", not sweep.done())
            finally:
                release.set()
            doc = upload.result()
            eq("upload commits before sweep rechecks references", sweep.result().stdout.strip(), "0 unreferenced objects")
            eq("concurrent upload survives", client.raw("GET", "/suite/api/documents/"+doc)[1], b"in flight")
        objects[key] = b"broken"
        check("corrupt download refused", client.raw("GET", path)[0] >= 400)
        objects[key] = b"second"
        assert a.cli("migrate-documents", "--to-database").returncode == 0
        assert a.cli("configure", "--unattended", "--set", "documents.storage=database").returncode == 0
        server.shutdown()
        eq("restored without S3", client.raw("GET", path)[1], b"second")
