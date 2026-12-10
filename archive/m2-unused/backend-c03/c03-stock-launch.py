from pathlib import Path
import json, os, subprocess, sys, tempfile, time

exe = Path(sys.argv[1]).resolve(strict=True)
root = Path(tempfile.mkdtemp(prefix='c03-stock-', dir=Path.cwd() / 'target'))
home = root / 'home'
home.mkdir()
env = {k:v for k,v in os.environ.items() if not k.startswith('NLE_PROJECT_')} | {'HOME': str(home)}
project = home / 'Library/Application Support/local.next-nle.desktop/projects/default/project.json'
print('evidence:', root, flush=True)
with (root / 'launch.log').open('w') as log:
    child = subprocess.Popen([str(exe)], env=env, stdout=log, stderr=log)
    try:
        deadline = time.monotonic() + 15
        while not project.exists() and child.poll() is None and time.monotonic() < deadline:
            time.sleep(.1)
        assert child.poll() is None and project.is_file()
        window = subprocess.run(['/usr/bin/swift', 'target/c03-window.swift', str(child.pid)], text=True, capture_output=True, timeout=20)
        assert child.poll() is None
        print(json.dumps({'stockProjectCreated':True, 'stockProcessAlive':True,'schema':json.loads(project.read_text())['schemaVersion'], 'windowId':window.stdout.strip(), 'windowLookupExit': window.returncode}), flush=True)
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=5)
