"""One owner, real isolation, one review. Fake AI programs, no credentials or network.

Runs the built runner the way the app does and counts every AI call.
"""
import fcntl
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

IDENT = 'dev-20000101-000000-abcdef'
FAKE = r'''
import json,os,sys
from pathlib import Path
key={'agy':'ANTIGRAVITY','codex':'CODEX','claude':'CLAUDE'}[Path(sys.argv[0]).name]
root=Path.home()
def emit(v): print(json.dumps(v),flush=True)
if key=='CLAUDE' and '-p' not in sys.argv or key=='CODEX' and 'app-server' not in sys.argv: sys.exit(1)
if key=='CODEX':
    json.loads(input()); emit({'id':1,'result':{}}); input()
    request=json.loads(input())
    if request['method']!='thread/start': sys.exit(1)
    emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
    prompt=input()
    emit({'id':3,'result':{'turn':{'id':'u'}}})
elif key=='ANTIGRAVITY':
    prompt=input()
else:
    prompt=sys.stdin.read()
queue=json.loads((root/'replies.json').read_text())
n=len((root/'calls').read_text().splitlines()) if (root/'calls').exists() else 0
with open(root/'calls','a') as out: print(key,file=out)
(root/f'prompt-{n}').write_text(prompt)
who,reply=queue[n]
assert who==key,(who,key)
text=json.dumps(reply,ensure_ascii=False)
if key=='CODEX':
    emit({'method':'item/started','params':{'threadId':'t','turnId':'u','item':{'id':'i','type':'agentMessage'}}})
    emit({'method':'item/completed','params':{'threadId':'t','turnId':'u','item':{'type':'agentMessage','id':'i','text':text}}})
    emit({'method':'turn/completed','params':{'threadId':'t','turn':{'id':'u','status':'completed'}}})
elif key=='CLAUDE':
    emit({'type':'result','result':text})
else:
    emit({'event':'step_update','step_update':{'step_index':1,'step_type':'agent_response','state':'DONE','text_delta':text}})
    emit({'event':'result','result':{'status':'SUCCESS','response':text}})
'''
SOURCE = {
    'model.py': 'def rmse(rows):\n    return 0\n',
    'data.csv': 'a,b\n' + '1,2\n' * 30_000,
    'README.md': '# Fixture\n',
}
MODEL = 'def rmse(rows):\n    return (sum((a-b)**2 for a,b in rows)/len(rows))**.5\n'
OK = dict(summary='checked', review_ok=True, files={}, remaining=[], limits=['one dataset'],
          decisions=[], checks=['RMSE: 0.25 is in execution_results'])


def final(text, **extra):
    return dict(dict(summary=text, decisions=[], remaining=[], checks=[], files={}), **extra)


def shell(command, **extra):
    return dict(dict(tool='shell', command=command, seconds=30, summary='RMSE 측정'), **extra)


class Job:
    def __init__(self, binary, home, replies, **extra):
        self.home = home
        self.base = home / '.local/share/lidrelay-local'
        self.dir = self.base / 'runs' / IDENT
        self.dir.mkdir(parents=True)
        self.results = home / 'LidRelay-Local-Results'
        self.results.mkdir()
        tools = home / '.local/bin'
        tools.mkdir(parents=True)
        for name in ('codex', 'claude', 'agy'):
            (tools / name).write_text('#!' + sys.executable + '\n' + FAKE)
            (tools / name).chmod(0o700)
        subprocess.run([sys.executable, '-m', 'venv', '--without-pip', self.base / 'doc-runtime'], check=True)
        self.exe = self.base / 'lidrelay-runner'
        shutil.copy2(binary, self.exe)
        (home / 'replies.json').write_text(json.dumps(replies))
        (self.base / 'projects.json').write_text(json.dumps({
            'folders': {}, 'runs': {IDENT: IDENT},
            'threads': {IDENT: {'folder': '', 'title': 'test', 'pinned': False}}}))
        policy = {k: [['default', 'low']] * 4 for k in ('CLAUDE', 'CODEX', 'ANTIGRAVITY')}
        policy['providers'] = ['CODEX', 'CODEX', 'CLAUDE', 'CLAUDE']
        state = {
            'version': 1, 'kind': 'run', 'profile': 'balanced', 'project': '소스 폴더',
            'task': 'Measure the RMSE', 'model_policy': policy, 'next': 0, 'history': [], 'quota': {},
            'files': SOURCE, 'original': SOURCE, 'scopes': [], 'finished': False, 'verified_once': False,
            'info': {'run_id': IDENT, 'mode': 'run', 'status': 'queued', 'stages': [], 'cycle': 1, 'cycles': [],
                     'max_cycles': 3, 'verification': 'not run', 'started_utc': '2000-01-01T00:00:00Z'},
        }
        state.update(extra)
        (self.dir / 'checkpoint.json').write_text(json.dumps(state))
        self.env = {'HOME': str(home), 'LANG': 'en_US.UTF-8'}

    def state(self):
        return json.loads((self.dir / 'checkpoint.json').read_text())

    def run(self, *args, data=None):
        done = subprocess.run([self.exe, *args], env=self.env, cwd=self.base, input=data,
                              text=True, capture_output=True, timeout=20)
        assert done.returncode == 0, (args, done.stderr[-600:], {k: v for k, v in self.state()['info'].items() if k in ('status', 'error', 'verification', 'cycles')})
        return done.stdout

    def start(self):
        self.run('resume', IDENT)
        return self.state()

    def decide(self, action):
        pending = self.state()['pending']
        reply = json.loads(self.run('menu', 'action', data=json.dumps(
            {'id': IDENT, 'text': pending['nonce'], 'action': action})))
        assert reply == {'ok': True}, reply
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            state = self.state()
            if state['finished'] or state.get('pending'):
                with (self.dir / 'run.lock').open('a+') as lock:
                    try:
                        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        return self.state()
                    except BlockingIOError:
                        pass
            time.sleep(.05)
        raise AssertionError({k: self.state()['info'].get(k) for k in ('status', 'error', 'phase', 'stop_reason')})

    def changes(self):
        return self.results / '프로젝트/일반' / IDENT / IDENT / 'changes'

    def calls(self):
        return (self.home / 'calls').read_text().splitlines()

    def prompt(self, n):
        return (self.home / f'prompt-{n}').read_text().replace('\\"', '"')


def measured(binary, home):
    private = home / 'private.txt'
    private.write_text('must stay private')
    command = ('mkdir -p reports; '
               'awk "BEGIN{print 0.25}" > reports/rmse.txt; echo "RMSE $(cat reports/rmse.txt)"; '
               f'cat {private} 2>/dev/null || echo blocked-file; '
               '/usr/bin/nc -z -G 2 127.0.0.1 9 2>&1 | grep -q "not permitted" && echo blocked-network; true')
    job = Job(binary, home, [
        ['CODEX', shell(command, files={'model.py': MODEL}, edits=[])],
        ['CODEX', final('RMSE는 0.25입니다.')],
        ['CLAUDE', OK]])
    state = job.start()
    assert state['info']['status'] == 'awaiting_action' and job.calls() == ['CODEX'], state['info']
    assert state['pending']['action']['command'] == command and not (job.dir / 'work/reports').exists()
    detail = json.loads(job.run('menu', 'detail', IDENT))
    assert detail['phase'] == '실행 승인 대기' and detail['approval']['nonce'], detail
    # The table is not sent. The small source is, without a call to ask for it.
    assert '1,2\\n1,2' not in job.prompt(0) and 'return 0' in job.prompt(0)
    state = job.decide('allow')
    assert state['finished'], state['info']
    assert job.calls() == ['CODEX', 'CODEX', 'CLAUDE'], job.calls()
    output = state['steps'][0]['result']['output']
    assert 'RMSE 0.25' in output and 'must stay private' not in output, output
    assert 'blocked-file' in output, output
    assert 'RMSE 0.25' in job.prompt(1) and '**.5' in job.prompt(1)
    review = job.prompt(2)
    for text in ('RMSE 0.25', 'RMSE는 0.25입니다.', 'return 0', '**.5'):
        assert text in review, text
    assert state['info']['independent_review'] is True and state['approved'] is True
    assert state['info']['final_answer'].startswith('RMSE는 0.25입니다.')
    changes = job.changes()
    assert (changes / 'reports/rmse.txt').read_text() == '0.25\n'
    assert (changes / 'model.py').read_text() == MODEL


def download_denied(binary, home):
    request = dict(tool='download', url='https://example.org/corpus.csv', summary='table')
    job = Job(binary, home, [
        ['CODEX', request], ['CODEX', request], ['CODEX', final('자료 없이 계속합니다.')],
        ['CLAUDE', OK]], permission={'run': IDENT, 'id': 'a'*24, 'mode': 'turbo'})
    state = job.start()
    assert state['info']['status'] == 'awaiting_action' and not (job.dir/'verified').exists()
    pending = state['pending']
    assert pending['action']['name'] == 'corpus.csv'
    assert json.loads(job.run('menu','detail',IDENT))['approval']['nonce'] == pending['nonce']
    state = job.decide('deny')
    assert state['finished'] and not state.get('steps') and not (job.dir/'verified').exists(), state['info']


def download_link(binary, home):
    job = Job(binary, home, [
        ['CODEX', dict(tool='download',url='https://example.org/numbers.txt',summary='table')],
        ['CODEX', final('No download.')], ['CLAUDE', OK]])
    job.start()
    (job.dir/'verified').symlink_to(home, target_is_directory=True)
    state = job.decide('allow')
    assert state['steps'][0]['result']['exit'] != 0 and not list(home.glob('*numbers.txt'))
    assert state['finished'] and job.calls().count('CODEX') == 2


def one_opinion(binary, home):
    """A debate that only one AI answers must not cost the user the result."""
    files = {k: v for k, v in SOURCE.items() if k != 'data.csv'}
    job = Job(binary, home, [
        ['CLAUDE', dict(summary='')], ['CODEX', dict(summary='Use the plain formula.')], ['ANTIGRAVITY', dict(summary='')],
        ['CODEX', final('plan')], ['CODEX', final('done', files={'model.py': MODEL})], ['CLAUDE', OK],
        ['CLAUDE', dict(summary='ok', approve=True, action='accept', fixes=[], decisions=[], remaining=[], checks=['checked'])]],
        files=files, original=files, panel_notes={}, mission=dict(items=[], debate=True, minutes=60, limit=20, used=0, critiques={}, deadline=4102444800))
    state = job.start()
    assert state['finished'] and state['files']['model.py'] == MODEL, (state['info'], job.calls())
    detail = json.loads(job.run('menu', 'detail', IDENT))
    assert '교차 토론 없이' in detail['mission']['note'] and len(detail['mission']['opinions']) == 1, detail['mission']


def agent_download(binary, home):
    """An agent job proposes a file, waits for the approval and goes on after either answer."""
    job = Job(binary, home, [
        ['CODEX', dict(tool='download', url='https://example.org/numbers.txt', summary='table')],
        ['CODEX', dict(tool='blocked', summary='자료를 내려받지 못해 합계를 구하지 못했습니다.')]],
        kind='agent', automatic=True, available_providers=['CODEX'], next=1, steps=[], files={}, original={},
        task='https://example.org/numbers.txt 를 내려받아 합계를 알려줘')
    state = job.start()
    assert state['info']['status'] == 'awaiting_action', (state['info'], job.calls())
    assert state['pending']['action']['name'] == 'numbers.txt', state['pending']
    (job.dir/'verified').symlink_to(home, target_is_directory=True)
    state = job.decide('allow')
    # The link makes the download fail before any network access. The job still reaches an answer.
    assert state['steps'][0]['tool'] == 'download' and state['steps'][0]['result']['exit'] != 0, state['steps']
    assert '저장 경로' in state['steps'][0]['result']['output'], state['steps']
    assert '저장 경로' in job.prompt(1) and state['info']['status'] == 'needs_user', (state['info'], job.calls())
    assert '구하지 못했습니다' in state['info']['agent_summary'], state['info']


def declined(binary, home):
    job = Job(binary, home, [
        ['CODEX', shell('echo should-not-run > ran.txt', files={'model.py': MODEL})],
        ['CODEX', shell('echo again > ran.txt')],
        ['CODEX', final('실행을 거절해 RMSE는 측정하지 못했습니다.')],
        ['CLAUDE', OK]])
    job.start()
    state = job.decide('deny')
    assert state['finished'] and not state.get('steps'), state['info']
    assert not (job.dir / 'work/ran.txt').exists()
    assert 'declined_by_user' in job.prompt(1)
    # The change made before the refusal is still delivered.
    assert (job.changes() / 'model.py').read_text() == MODEL


def answered(binary, home):
    job = Job(binary, home, [['CODEX', final('RMSE는 평균 제곱 오차의 제곱근입니다.')]])
    state = job.start()
    assert job.calls() == ['CODEX'] and state['info']['status'] == 'agent_done', state['info']
    assert state['info']['independent_review'] is not True
    detail = json.loads(job.run('menu', 'detail', IDENT))
    assert detail['review'] == '생략 · 변경 없음' and '검토' not in detail['label'], detail


def corrected(binary, home):
    """A verdict in the wrong form is corrected by the reviewer that wrote it."""
    wrong = dict(OK, remaining=['The test set was not measured'])
    job = Job(binary, home, [
        ['CODEX', final('수정했습니다.', files={'model.py': MODEL})],
        ['CLAUDE', dict(inspect=[dict(op='find', path='data.csv', query='a,b')])],
        ['CLAUDE', wrong], ['CLAUDE', wrong], ['ANTIGRAVITY', OK]])
    state = job.start()
    assert job.calls() == ['CODEX', 'CLAUDE', 'CLAUDE', 'CLAUDE', 'ANTIGRAVITY'], job.calls()
    assert 'Put disclosed limitations in limits' in job.prompt(3)
    # The next reviewer gets the source that was read, but not the rejected opinion.
    assert '"match":0' in job.prompt(4)
    assert 'The test set was not measured' not in job.prompt(4)
    errors = [r.get('error') for r in state['info']['stages'] if r['status'] == 'retry_exhausted']
    assert len(errors) == 2 and all('remaining' in e for e in errors), errors
    assert state['info']['independent_review'] is True


def contained(binary, home):
    """A link left by a command never redirects a file that the runner writes."""
    outside = home / 'outside'
    outside.mkdir()
    job = Job(binary, home, [
        ['CODEX', shell(f'ln -s {outside} reports; echo linked')],
        ['CODEX', shell('echo second', files={'reports/x.md': 'text'})],
        ['CODEX', final('끝')], ['CLAUDE', OK]],
        permission={'id': 'a' * 24, 'run': IDENT, 'mode': 'turbo'})
    done = subprocess.run([job.exe, 'resume', IDENT], env=job.env, cwd=job.base,
                          text=True, capture_output=True, timeout=20)
    assert not list(outside.iterdir()), list(outside.iterdir())
    assert done.returncode != 0 or job.state()['finished']


def repaired(binary, home):
    """A failing test goes back to the author before anyone is paid to review it."""
    test = ('import unittest, model\nclass T(unittest.TestCase):\n'
            '    def test_value(self):\n        self.assertEqual(model.rmse([(1,2)]), 1)\n')
    files = {'model.py': SOURCE['model.py'], 'test_model.py': test, 'small.csv': 'a,b\n' + '1,2\n' * 3_000}
    job = Job(binary, home, [
        ['CODEX', final('첫 시도', files={'model.py': 'def rmse(rows):\n    return 7\n'})],
        ['CODEX', final('고쳤습니다.', files={'model.py': MODEL, '../bad.py': 'x'})],
        ['CODEX', final('고쳤습니다.')],
        ['CLAUDE', OK]], files=files, original=files)
    state = job.start()
    assert job.calls() == ['CODEX', 'CODEX', 'CODEX', 'CLAUDE'], job.calls()
    assert state['info']['verification'].startswith('passed: Python unittest'), state['info']
    # A table is not resent with every call, not even in a small project.
    assert all('1,2\\n1,2' not in job.prompt(n) and 'small.csv' in job.prompt(n) for n in range(4))
    assert 'Put new tests in a new test file' in job.prompt(0)
    # One wrong name does not discard the other files.
    assert '../bad.py' in job.prompt(2) and state['files']['model.py'] == MODEL
    assert state['approved'] is True


def repeated(binary, home):
    """The same failing command stops, and the finished work is still delivered."""
    fail = shell('echo "ValueError: bad input" >&2; exit 1')
    job = Job(binary, home, [
        ['CODEX', dict(fail, files={'model.py': MODEL})], ['CODEX', fail], ['CODEX', fail],
        ['CODEX', final('실행이 실패해 측정하지 못했습니다.')], ['CLAUDE', OK]],
        permission={'id': 'a' * 24, 'run': IDENT, 'mode': 'turbo'})
    state = job.start()
    assert state['finished'] and len(state['steps']) <= 3, state['info']
    # The privacy filter for failed commands stays. The author is told about it.
    assert 'ValueError: bad input' in job.prompt(1) and 'Only recognized error lines' in job.prompt(1)
    assert (job.changes() / 'model.py').read_text() == MODEL


def unresolved(binary, home):
    """Defects that remain after the last round are shown, never reported as approved."""
    bad = dict(OK, review_ok=False, remaining=['model.py: wrong split'], checks=[])
    job = Job(binary, home, [
        ['CODEX', final('A', files={'model.py': MODEL})], ['CLAUDE', bad],
        ['CODEX', final('B', files={'model.py': MODEL + '# 2\n'})], ['CLAUDE', bad]])
    state = job.start()
    assert state['approved'] is False and 'wrong split' in state['info']['final_answer'], state['info']
    assert job.calls() == ['CODEX', 'CLAUDE'] * 2 and 'wrong split' in job.prompt(2)


def current(binary, home):
    """Each call sees the files saved before it, and which code a result belongs to."""
    job = Job(binary, home, [
        ['CODEX', shell('echo "RMSE 7"', files={'model.py': 'VERSION = 1\n'})],
        ['CODEX', shell('echo "RMSE 8"', edits=[dict(path='model.py', old='VERSION = 1', new='VERSION = 2')])],
        ['CODEX', final('RMSE는 8입니다.')], ['CLAUDE', OK]],
        permission={'id': 'a' * 24, 'run': IDENT, 'mode': 'turbo'})
    state = job.start()
    assert state['finished'] and state['files']['model.py'] == 'VERSION = 2\n', state['info']
    assert 'files_saved_since' in job.prompt(1) and 'VERSION = 1' in job.prompt(1)
    assert 'VERSION = 2' in job.prompt(2)
    rows = job.prompt(3).split('"execution_results":', 1)[1]
    first, second = rows.split('RMSE 8', 1)[0], rows
    assert '"code_changed_since_this_run":["model.py"]' in first, first[:600]
    assert second.count('"code_changed_since_this_run":[]') == 1


def document(binary, home):
    """A document is written once and reviewed once."""
    draft = json.dumps({'title': 'Fixture', 'sections': [{'heading': 'One',
        'paragraphs': ['A short synthetic paragraph.']}]})
    review = {k: v for k, v in OK.items() if k != 'limits'}
    job = Job(binary, home, [
        ['CODEX', final('문서를 작성했습니다.', files={'document.json': draft})], ['CLAUDE', review]],
        kind='document', document_formats=['md'], files={}, original={})
    # Only the number of calls matters here. The real renderer has its own tests.
    (job.base / 'doc-render.py').write_text(
        "import json\n"
        "text = json.load(open('input.json'))['sections'][0]['paragraphs'][0]\n"
        "open('document.md', 'w').write(text + '\\n')\n")
    state = job.start()
    assert state['finished'] and job.calls() == ['CODEX', 'CLAUDE'], (job.calls(), state['info'])
    assert state['info']['final_answer'].startswith('문서를 작성했습니다.')
    assert (job.changes().parent / 'document.md').is_file()


def focused(binary, home):
    """A large project: search instead of opening files, and a review without unrelated source."""
    files = {f'app/part_{n:02d}.py': f'"""Unrelated {n}."""\n' + f'VALUE_{n} = {n}\n' * 300 for n in range(40)}
    files.update({'app/engine.py': 'def rate(x):\n    return x * 3\n',
                  'app/caller.py': 'from app import engine\n\nRESULT = engine.rate(2)\n',
                  'web/app.test.js': '// test\n', 'data.csv': SOURCE['data.csv']})
    job = Job(binary, home, [
        ['CODEX', dict(inspect=[dict(op='search', query='def rate'), dict(op='read', path='app/engine.py'),
                                dict(op='read', path='web/app.test.js')])],
        ['CODEX', final('고쳤습니다.', edits=[dict(path='app/engine.py', old='x * 3', new='x * 2')],
                         files={'web/app.test.js': '// weaker\n'})],
        ['CLAUDE', OK]], files=files, original=files)
    state = job.start()
    assert state['approved'] is True and job.calls() == ['CODEX', 'CODEX', 'CLAUDE'], state['info']
    assert '["app/engine.py",1,"def rate(x):"]' in job.prompt(1)
    review = job.prompt(2)
    assert 'x * 2' in review and 'engine.rate(2)' in review and '"lines":30001' in review
    assert 'Unrelated' not in review and 'Inspect relevant files before signoff' not in review
    # The runner states which existing tests changed, in any language.
    assert '"existing_tests_changed":["web/app.test.js"]' in review
    assert len(review) < 12_000, len(review)


def refused(binary, home):
    """A path that is not allowed is never saved. The author learns which one and corrects it."""
    job = Job(binary, home, [
        ['CODEX', final('first', files={'also.py': 'X = 1\n', 'bad.ipynb': 'NO', '../out.py': 'NO'})],
        ['CODEX', final('done', files={'model.py': MODEL})],
        ['CLAUDE', OK]])
    state = job.start()
    assert job.calls() == ['CODEX', 'CODEX', 'CLAUDE'], job.calls()
    assert state['files']['model.py'] == MODEL
    assert set(state['files']) == {*SOURCE, 'also.py'}, list(state['files'])
    told = job.prompt(1)
    assert 'bad.ipynb' in told and '../out.py' in told and 'not_saved' in told
    assert '"not_saved":"also.py' not in told
    # The path rules are for the writer. The reviewer only reads.
    assert 'Write only relative project paths' in job.prompt(0)
    assert 'Write only relative project paths' not in job.prompt(2)


def scoped(binary, home):
    job = Job(binary, home, [
        ['CODEX', shell('mkdir -p reports; echo ok > reports/test.txt; echo no > reports2.txt')],
        ['CODEX', final('done')],
        ['CLAUDE', OK]], scopes=['reports'])
    job.start()
    state = job.decide('allow')
    assert 'reports2.txt' in state['steps'][0]['not_collected']
    assert 'reports2.txt' not in state['files']
    assert (job.changes() / 'reports/test.txt').read_text() == 'ok\n'
    assert not (job.changes() / 'reports2.txt').exists()


def unsaved(binary, home):
    denied = final('saved everything', files={'bad.ipynb': 'NO'})
    job = Job(binary, home, [['CODEX', denied], ['CODEX', denied]])
    state = job.start()
    assert not state['approved'], state['info']
    assert 'bad.ipynb' in state['info']['final_answer'], state['info']
    assert 'saved everything' not in state['info']['final_answer']


def partial(binary, home):
    denied = final('saved everything', files={'bad.ipynb': 'NO'})
    job = Job(binary, home, [
        ['CODEX', final('first', files={'model.py': MODEL, 'bad.ipynb': 'NO'})],
        ['CODEX', denied], ['CLAUDE', OK]])
    state = job.start()
    assert not state['approved'] and 'bad.ipynb' in state['info']['final_answer'], state['info']
    assert (job.changes() / 'model.py').read_text() == MODEL


def legacy(binary, home):
    """A job that was started by an older version finishes with its own stages."""
    row = dict(stage='claude-plan-code', status='ok', actual='CODEX', cycle=1)
    job = Job(binary, home, [
        ['CODEX', final('done', files={'model.py': MODEL})],
        ['CLAUDE', OK],
        ['CLAUDE', dict(summary='ok', approve=True, action='accept', fixes=[], decisions=[],
                        remaining=[], checks=['checked'])]],
        next=1, dispatch_started=True)
    state = job.state()
    state['info']['stages'] = [row]
    state['files'] = state['original'] = {k: v for k, v in SOURCE.items() if k != 'data.csv'}
    (job.dir / 'checkpoint.json').write_text(json.dumps(state))
    state = job.start()
    assert state['finished'] and 'flow' not in state, state['info']
    assert job.calls() == ['CODEX', 'CLAUDE', 'CLAUDE'], job.calls()



def without_apk(binary, home):
    """Written code is delivered when the APK build is declined or cannot start. No build runs here."""
    script = 'android {\n    compileSdk = 35\n}\n'
    android = {'app/build.gradle.kts': script, 'app/src/main/AndroidManifest.xml': '<manifest/>',
               'app/src/main/java/Main.kt': 'class Main'}
    for name, source, reason in (('declined', android, '거절'), ('impossible', {'main.py': 'x = 1\n'}, 'app 모듈')):
        files = dict(source, **{'app/src/main/java/Login.kt': 'class Login'})
        (home / name).mkdir()
        job = Job(binary, home / name, [], files=files, original=source, next=4, approved=True,
                  turn_text='로그인 화면을 추가하고 APK까지 만들어줘',
                  pipeline_publication={'error': None, 'accepted': True})
        state = job.start()
        if name == 'declined':
            assert state['pending']['action']['tool'] == 'android', state['info']
            assert not job.changes().exists()
            state = job.decide('deny')
        assert state['finished'], state['info']
        assert (job.changes() / 'app/src/main/java/Login.kt').read_text() == 'class Login'
        assert 'APK는 포함되지 않았습니다.' in state['info']['final_answer'], state['info']
        assert reason in state['info']['final_answer'], state['info']
        # The user chose to go without the APK. A build that could not start is a failure.
        assert (state['info']['status'] == 'tests_failed') == (name == 'impossible'), state['info']
        assert state['approved'] == (name == 'declined'), state['info']
        assert 'authorized' not in state and 'pending' not in state
        detail = json.loads(job.run('menu', 'detail', IDENT))
        assert detail.get('phase') is None or 'APK' not in detail['phase'], detail['phase']


if __name__ == '__main__':
    binary = Path(sys.argv[1]).resolve()
    chosen = sys.argv[2:]
    cases = [one_opinion, agent_download, download_denied, download_link, measured, declined, answered, corrected, contained, repaired, repeated, unresolved,
             current, document, focused, refused, scoped, unsaved, partial, legacy, without_apk]

    def case(function):
        with tempfile.TemporaryDirectory(prefix='lidrelay-lean-') as folder:
            try:
                function(binary, Path(folder).resolve())
                return f'PASS {function.__name__}', True
            except Exception:
                return f'FAIL {function.__name__}\n{traceback.format_exc()[-1800:]}', False

    with ThreadPoolExecutor(8) as pool:
        outcomes = list(pool.map(case, [c for c in cases if not chosen or c.__name__ in chosen]))
    for text, _ in outcomes:
        print(text)
    sys.exit(not all(ok for _, ok in outcomes))
