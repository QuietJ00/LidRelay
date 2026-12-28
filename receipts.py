"""Private submission journal. A disconnected client can probe without resending files."""
import fcntl
import json
import os
import re
import time
import tempfile
from pathlib import Path
from contextlib import contextmanager

BASE = Path(__file__).resolve().parent
ROOT = BASE / 'receipts'

def write(path, value):
    with tempfile.NamedTemporaryFile(mode='w', dir=ROOT, delete=False) as stream:
        json.dump(value, stream)
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(stream.name, path)

@contextmanager
def journal(key):
    if not isinstance(key, str) or not re.fullmatch('[0-9a-fA-F-]{32,64}', key):
        raise ValueError('요청 ID가 잘못되었습니다.')
    ROOT.mkdir(mode=0o700, exist_ok=True)
    path = ROOT / key
    with (ROOT / (key+'.lock')).open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield path

# The bridge can be killed between the journal entry and the job registration.
# No launch can still hold the lock at this point. A detached runner that
# registers later is caught by its exclusive .run marker.
STALE = 120

def abandoned(path, value):
    return ('id' not in value and value.get('state') == 'pending' and not path.with_suffix('.run').exists()
            and time.time() - path.stat().st_mtime > STALE)

def previous(path):
    if not path.exists():
        return {'state':'absent','message':'아직 등록되지 않았습니다.'}
    value = json.loads(path.read_text())
    if 'id' not in value:
        marker = path.with_suffix('.run')
        if marker.exists():
            run = marker.read_text().strip()
            if re.fullmatch(r'dev-\d{8}-\d{6}-[a-f0-9]{6}',run) and (BASE/'runs'/run/'checkpoint.json').is_file():
                value.update(id=run,state='accepted',message='접수 기록을 복구했습니다. 실행 상태를 확인하세요.')
                write(path,value)
    if abandoned(path,value):
        return {'state':'absent','message':'이전 접수가 중단되어 다시 보냅니다.'}
    return value

def cancel(path):
    """Refuse this request from now on, unless it already became a job.

    A stopped client only closes its connection. The worker may already hold every byte
    and still be preparing the files, so the refusal has to be recorded here.
    """
    old = previous(path)
    if old['state'] != 'absent':
        return old
    value = {'state':'cancelled','message':'전송을 중지했습니다.'}
    write(path,value)
    return value

def once(key, fingerprint, launch):
    with journal(key) as path:
        old = previous(path)
        if path.exists():
            saved = json.loads(path.read_text())
            if saved.get('state') == 'cancelled':
                return old
            if saved.get('digest') != fingerprint:
                raise ValueError('기존 요청과 입력이 다릅니다. 새 요청으로 보내세요.')
            if old['state'] != 'absent':
                return old
        write(path,dict(state='pending',digest=fingerprint,message='접수 확인 중입니다. 작업 목록을 확인하세요.'))
        try:
            result = launch(key)
        except Exception:
            if not path.with_suffix('.run').exists():
                path.unlink()
                raise
            # An earlier, interrupted delivery registered this request first.
            old = previous(path)
            if 'id' in old:
                return old
            raise
        if result.get('id'):
            write(path,dict(result,state='accepted',digest=fingerprint))
        return result
