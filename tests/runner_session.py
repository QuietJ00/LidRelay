"""Local pipes, synthetic job metadata and a separate writer. No model calls."""
import json
import select
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def exercise(home, edition):
    base = home / '.local/share' / edition
    cli = base / 'lidrelay-runner'
    db = dict(threads={}, runs={}, folders={})
    for i in range(4):
        key = f'dev-20261003-153000-{i:06x}'
        db['threads'][key] = dict(title=f'자료 분석 {i}', folder='', pinned=False)
        db['runs'][key] = key
        job = base / 'runs' / key
        job.mkdir(parents=True)
        info = dict(run_id=key, mode='agent', status='completed', started_utc='2026-10-03T15:30:00Z')
        state = dict(kind='agent', finished=True, profile='balanced', task='요약', info=info)
        (job/'checkpoint.json').write_text(json.dumps(state))
    (base/'projects.json').write_text(json.dumps(db))
    shutil.copy2(sys.argv[1], cli)
    env = dict(HOME=str(home), PATH='/usr/bin:/bin', LANG='en_US.UTF-8')
    with subprocess.Popen([cli,'menu','session'], env=env, cwd=base,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        try:
            def read(**request):
                child.stdin.write(json.dumps(request).encode()+b'\n')
                child.stdin.flush()
                header = child.stdout.readline()
                while header == b'change\n':
                    header = child.stdout.readline()
                assert header.startswith(b'data '), header
                return json.loads(child.stdout.read(int(header.split()[1])))
            ready = child.stdout.readline()
            assert ready == (b'ready 1 1\n' if sys.platform == 'darwin' else b'ready 1 0\n'), ready
            assert 'error' in read(op='action', action='trash', thread=key)
            assert 'error' in read(op='detail', id='../')
            first = read(op='sync', thread=key)
            assert len(first['jobs']) == 4
            assert first['turns'][0]['id'] == key
            previous = dict(op='sync',thread=key,revision=first['revision'],stamp=first['stamp'])
            unchanged = read(**previous)
            assert 'jobs' not in unchanged and 'turns' not in unchanged
            result = subprocess.check_output([cli,'menu','projects'], cwd=base, env=env,
                input=json.dumps(dict(action='rename',thread=key,name='테스트 폴더')).encode(),timeout=8)
            assert 'error' not in json.loads(result), result[:150]
            if sys.platform == 'darwin':
                assert select.select([child.stdout], [], [], 4)[0], 'no update event'
                assert child.stdout.readline() == b'change\n'
            newer = read(**previous)
            patch = newer['jobsPatch']
            assert len(patch['order']) == 4 and patch['base'] == first['revision']
            assert [r['id'] for r in patch['changed']] == [key]
            assert 'jobs' in read(**previous), 'stale revision must recover a full list'
            assert 'jobs' in read(op='jobs')
            child.stdin.close()
            assert child.wait(timeout=5) == 0
        finally:
            if child.poll() is None:
                child.kill()
    print('PASS', edition, 'session events and deltas')


with tempfile.TemporaryDirectory() as tmp:
    for variant in ('lidrelay','lidrelay-local'):
        exercise(Path(tmp).resolve()/variant, variant)
