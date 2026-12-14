"""Serves a folder the way GitHub Pages does: under a path, with 404.html for unknown addresses."""
import http.server, os, sys

root, base, port = sys.argv[1], sys.argv[2], int(sys.argv[3])

class Pages(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        if path in ("/", base): self.send_response(302); self.send_header("location", base + "/"); self.end_headers(); return
        inside = path.startswith(base + "/")
        self.path = path[len(base):] if inside else "/404.html"
        file = self.translate_path(self.path)
        if os.path.isdir(file): file = os.path.join(file, "index.html")
        if inside and os.path.isfile(file): return super().do_GET()
        body = open(os.path.join(root, "404.html"), "rb").read()
        self.send_response(404); self.send_header("content-type", "text/html; charset=utf-8"); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass

print(f"http://localhost:{port}{base}/")
http.server.ThreadingHTTPServer(("127.0.0.1", port), lambda *a: Pages(*a, directory=root)).serve_forever()
