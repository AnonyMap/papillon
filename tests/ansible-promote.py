"""After cargo build, run the real play and CLI against two local HTTPS APIs."""
import http.server
import json
import os
from pathlib import Path
import ssl
import subprocess
import tempfile
import threading

root = Path(__file__).resolve().parents[1]
application = '00000000-0000-0000-0000-000000000001'
calls = []


class API(http.server.BaseHTTPRequestHandler):
    def reply(self, data):
        payload = data if isinstance(data, bytes) else json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        assert self.headers['appian-api-key'] == self.server.key
        if self.path.endswith('/package-zip'):
            self.reply(b'unique-test-snapshot')
        elif self.path.endswith('/log'):
            self.reply(b'import log')
        else:
            errors = 1 if invalid and '/inspections/' in self.path else 0
            self.reply(dict(status='COMPLETED', summary=dict(problems=dict(totalErrors=errors))))

    def do_POST(self):
        assert self.headers['appian-api-key'] == self.server.key
        body = self.rfile.read(int(self.headers['Content-Length']))
        action = self.headers['Action-Type']
        route = self.path.split('/')[-1]
        calls.append((self.server.key, route, action))
        if action == 'export':
            assert application.encode() in body
        else:
            assert b'unique-test-snapshot' in body
        if route == 'comparisons':
            self.reply(dict(objects=[dict(name='Example', status='CHANGED')],
                            problems=[dict(message='blocked test-private-key and prod-private-key')] if blocked else []))
        else:
            self.reply(dict(uuid='job'))


with tempfile.TemporaryDirectory(dir=root / 'target') as home:
    def openssl(*args):
        subprocess.run(['openssl', *args], cwd=home, check=True)

    openssl('req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256',
            '-nodes', '-subj', '/CN=test CA', '-keyout', 'ca.key', '-out', 'ca.pem',
            '-addext', 'basicConstraints=critical,CA:TRUE')
    openssl('req', '-new', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256',
            '-nodes', '-subj', '/CN=localhost', '-keyout', 'server.key', '-out', 'server.csr')
    Path(home, 'ext').write_text('subjectAltName=DNS:localhost\n')
    openssl('x509', '-req', '-in', 'server.csr', '-CA', 'ca.pem', '-CAkey', 'ca.key',
            '-CAcreateserial', '-extfile', 'ext', '-out', 'server.pem')
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(Path(home, 'server.pem'), Path(home, 'server.key'))
    vault = {}
    for name in ['test', 'prod']:
        server = http.server.HTTPServer(('127.0.0.1', 0), API)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        server.key = name + '-private-key'
        vault[name] = dict(url=f'https://localhost:{server.server_port}', key=server.key)
        threading.Thread(target=server.serve_forever, daemon=True).start()

    inputs = dict(vault_promotion=vault, application_uuid=application, promote_to='prod',
                  promotion_log_dir=home, papillon_cli=str(root / 'target/debug/papillon'))
    for approved, blocked, invalid in [(False, False, False), (True, True, False),
                                       (True, False, True), (True, False, False)]:
        calls.clear()
        before = set(Path(home).glob('*.log'))
        Path(home, 'inputs.json').write_text(json.dumps(inputs))
        cmd = ['ansible-playbook', '-i', 'localhost,', 'deploy/ansible/promote.yml',
               '-e', '@' + home + '/inputs.json']
        if approved:
            cmd.extend(['-e', 'confirm_prod=prod'])
        run = subprocess.run(cmd, cwd=root, capture_output=True, text=True, timeout=60,
                             env=dict(os.environ, ANSIBLE_HOME=home, TMPDIR=home, ANSIBLE_REMOTE_TEMP=home + "/tmp",
                                      PAPILLON_HOME=home, PAPILLON_HTTPS_CA_FILE='ca.pem'))
        output = run.stdout + run.stderr
        assert '-private-key' not in output
        assert (run.returncode == 0) == (approved and not blocked and not invalid), output
        logs = set(Path(home).glob('*.log')) - before
        if not approved:
            assert not calls and not logs and 'confirm_prod' in output, output
            continue
        assert len(logs) == 1, output
        log = logs.pop()
        assert log.stat().st_mode & 0o777 == 0o600
        assert 'CHANGED' in log.read_text() and ('blocked' in log.read_text()) == blocked, output
        if blocked:
            assert 'blocked [redacted] and [redacted]' in output, output
            assert '-private-key' not in log.read_text()
        if invalid:
            assert 'The package has errors' in output, output
        assert not list(Path(home).rglob('application.zip'))
        expected = [('test-private-key', 'deployments', 'export'),
                    ('prod-private-key', 'comparisons', 'import')]
        if not blocked:
            expected.append(('prod-private-key', 'inspections', 'import'))
            if not invalid:
                expected.append(('prod-private-key', 'deployments', 'import'))
        assert calls == expected, output
