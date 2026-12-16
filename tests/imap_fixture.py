"""Disposable loopback IMAP server. IMAP_LOCAL=1 uses a local Node module instead of a container."""
from contextlib import contextmanager
from email.message import EmailMessage
from email.policy import SMTP
import imaplib, os, subprocess, time

@contextmanager
def inbox(engine, port):
    script = f'require("hoodiecrow-imap")({{}}).listen({port}, "127.0.0.1")'
    name = f"papillon-imap-{os.getpid()}"
    local = os.getenv("IMAP_LOCAL") == "1"
    cmd = ["node", "-e", script] if local else [
        engine, "run", "--rm", "--name", name, "--network", "host", "-w", "/tmp",
        "docker.io/library/node:22-alpine", "sh", "-ec",
        'npm install --ignore-scripts --no-audit --no-fund hoodiecrow-imap@2.1.0 && node -e "$1"', "sh", script]
    proc = subprocess.Popen(cmd)
    try:
        for _ in range(360):
            if proc.poll() is not None: raise AssertionError("IMAP server exited")
            try:
                imap = imaplib.IMAP4("127.0.0.1", port, timeout=5)
                break
            except OSError: time.sleep(.25)
        else: raise AssertionError("IMAP server did not start")
        with imap:
            imap.login("testuser", "testpass")
            def send(subject, files=(), results=()):
                m = EmailMessage(policy=SMTP)
                for result in results: m["Authentication-Results"] = result
                m["From"], m["Subject"] = "Ada <ada@example.org>", subject
                m.set_content("First line\nRésumé")
                for name, data in files:
                    m.add_attachment(data, maintype="application", subtype="octet-stream", filename=name)
                assert imap.append("INBOX", None, None, m.as_bytes())[0] == "OK"
            yield send
    finally:
        if not local: subprocess.run([engine, "rm", "-f", name], capture_output=True)
        if proc.poll() is None: proc.terminate()
        proc.wait(timeout=10)
