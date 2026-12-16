"""Exercise Papillon's HTTPS client against a private CA. Needs openssl and cargo build."""
import http.server
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

binary = Path(__file__).resolve().parents[1] / "target/debug/papillon"


class Probe(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.path == "/health/ready" else 404)
        self.send_header("Content-Length", str(len(b"private probe")))
        self.end_headers()
        self.wfile.write(b"private probe")


with tempfile.TemporaryDirectory() as home:
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=home, check=True, stdout=subprocess.DEVNULL)

    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-nodes", "-subj", "/CN=test CA", "-keyout", "ca.key", "-out", "ca.pem",
            "-addext", "basicConstraints=critical,CA:TRUE")
    openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-nodes", "-subj", "/CN=localhost", "-keyout", "server.key", "-out", "server.csr")
    Path(home, "ext").write_text("subjectAltName=DNS:localhost\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-extfile", "ext", "-out", "server.pem")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(Path(home, "server.pem"), Path(home, "server.key"))
    with http.server.HTTPServer(("127.0.0.1", 0), Probe) as server:
        server.socket = context.wrap_socket(server.socket, server_side=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()

        def health(host, **settings):
            return subprocess.run([binary, "health", "--url", f"https://{host}:{server.server_port}"],
                                  env={"PATH": os.environ["PATH"], "PAPILLON_HOME": home, **settings},
                                  capture_output=True, text=True, timeout=15)

        assert health("localhost").returncode != 0
        r = health("localhost", PAPILLON_HTTPS_CA_FILE="ca.pem")
        assert r.returncode == 0 and "private probe" in r.stdout, r
        assert health("127.0.0.1", PAPILLON_HTTPS_CA_FILE="ca.pem").returncode != 0
        r = health("localhost", PAPILLON_HTTPS_CA_FILE="ext")
        assert r.returncode != 0 and "no PEM certificates" in r.stderr, r
        server.shutdown()
