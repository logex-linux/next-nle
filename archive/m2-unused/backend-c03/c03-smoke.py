from pathlib import Path
import json, os, subprocess, sys, tempfile, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

requests = []
class ProbeSink(BaseHTTPRequestHandler):
    def do_GET(self):
        requests.append(self.path)
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b'Navigation should never reach this server')

listener = ThreadingHTTPServer(('127.0.0.1', 45673), ProbeSink)
Thread(target=listener.serve_forever, daemon=True).start()

repo = Path.cwd()
exe = Path(sys.argv[1]).resolve(strict=True)
evidence = Path(tempfile.mkdtemp(prefix='c03-wkwebview-', dir=repo / 'target'))
fixture = json.loads((repo / 'packages/contracts/fixtures/project.valid.json').read_text())
print('evidence:', evidence, flush=True)

for mode, locator, name in [('default', 'project.json', '默认工程'), ('cli', '工程.json', 'C03 CLI'), ('env', 'nested/env.json', 'C03 ENV')]:
    home = evidence / mode / 'home'
    home.mkdir(parents=True)
    base = {'HOME': str(home)}
    env = {k:v for k,v in os.environ.items() if not k.startswith('NLE_PROJECT_')} | base
    args = [str(exe)]
    if mode == 'default':
        root = home / 'Library/Application Support/local.next-nle.desktop/projects/default'
    else:
        root = evidence / mode / '中文 project with spaces'
        path = root / locator
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(fixture | {'name': name, 'schemaVersion': '1.1.0'}))
        if mode == 'cli':
            env |= {'NLE_PROJECT_ROOT': '/should-not-win', 'NLE_PROJECT_LOCATOR': 'should-not-win.json'}
            args += ['--project-root', str(root), '--project-locator=' + locator]
        else:
            env |= {'NLE_PROJECT_ROOT': str(root), 'NLE_PROJECT_LOCATOR': locator}
    proof = root / 'wkwebview-verified.json'
    with (evidence / (mode + '.log')).open('w') as log:
        process = subprocess.Popen(args, env=env, stdout=log, stderr=log)
        try:
            deadline = time.monotonic() + 20
            while not proof.exists() and process.poll() is None and time.monotonic() < deadline:
                time.sleep(0.15)
            if not proof.exists():
                raise RuntimeError(f'{mode}: no proof file, process status {process.poll()}')
            opened = json.loads((root / locator).read_text())
            saved = json.loads(proof.read_text())
            assert saved['id'] == opened['id'] and saved['name'] == name
            assert saved['schemaVersion'] == '1.1.0'
            script = f'tell application "System Events" to tell (first application process whose unix id is {process.pid}) to get {{name, position, size}} of front window'
            window = subprocess.run(['/usr/bin/osascript', '-e', script], text=True, capture_output=True, timeout=8)
            assert not requests, f'cross-origin network requests: {requests}'
            assert window.returncode == 0, window.stderr
            print(json.dumps({'mode':mode, 'status':'PASS', 'locator':locator, 'projectId':saved['id'], 'windowAX':window.stdout.strip(), 'windowAXExit':window.returncode, 'crossOriginRequests':len(requests)}, ensure_ascii=False), flush=True)
            if mode == 'cli':
                capture = subprocess.run(['/usr/bin/swift', str(repo / 'target/c03-window.swift'), str(process.pid)], text=True, capture_output=True, timeout=15)
                if capture.returncode == 0 and capture.stdout.strip().isdigit():
                    picture = subprocess.run(['/usr/sbin/screencapture', '-x', '-l', capture.stdout.strip(), str(evidence / 'cli-window.png')], capture_output=True, timeout=10)
                    print('screenshot exit:', picture.returncode, picture.stderr.decode(), flush=True)
                else:
                    print('window-id lookup:', capture.returncode, capture.stderr, flush=True)
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill(); process.wait(timeout=5)
