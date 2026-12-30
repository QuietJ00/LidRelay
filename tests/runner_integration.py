"""No user credentials or network. Drive both installed layouts as a client would."""
import fcntl
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

FIXTURE = r'''
import json,os,sys,time
from pathlib import Path
def emit(v): print(json.dumps(v),flush=True)
def read(): return json.loads(input())
key={'agy':'ANTIGRAVITY','codex':'CODEX','claude':'CLAUDE'}[Path(sys.argv[0]).name]
if key=='CLAUDE' and '-p' not in sys.argv or key=='CODEX' and 'app-server' not in sys.argv: sys.exit(1)
root=Path.home()
if key!=(root/'provider').read_text(): sys.exit(1)
if key=='ANTIGRAVITY':
    # The request arrives as one user message, never as an argument other users can read.
    assert sys.argv[sys.argv.index('--input-format')+1]=='stream-json' and '-p' not in sys.argv
    message=read()
    assert message['event']=='user' and message['message']['role']=='user' and message['message']['content']
if key=='CODEX':
    assert read()['method']=='initialize'
    emit({'id':1,'result':{}})
    assert read()['method']=='initialized'
    request=read()
    if request['method']=='account/rateLimits/read':
        reset=int((root/'quota-reset').read_text())
        emit({'id':2,'result':{'rateLimits':{'primary':{
            'usedPercent':100 if time.time()<reset else 0,
            'windowDurationMins':300,'resetsAt':max(reset,int(time.time())+1)
        }}}})
        sys.exit(0)
    start=request['params']
    assert start['ephemeral'] and start['approvalPolicy']=='never' and start['sandbox']=='read-only'
    emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
    assert read()['method']=='turn/start'
    emit({'id':3,'result':{'turn':{'id':'u'}}})
with open(root/'calls','a') as out:print(key,file=out)
events=json.loads((root/'streams.json').read_text())
for event in next(case['events'] for case in events if case['provider']==key):
    emit(event)
    if '완' in str(event) and '료' not in str(event):
        for _ in range(120):
            if (root/'release').exists():break
            time.sleep(.1)
        else:sys.exit(3)
'''

def wait(predicate, process=None, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        if process is not None and process.poll() is not None:
            raise AssertionError((process.returncode,process.stderr.read()[:400]))
        time.sleep(.04)
    raise AssertionError('Timeout')


def test_cli_update(binary, home, edition):
    base = home / '.local/share' / edition
    base.mkdir(parents=True)
    runner = base / 'lidrelay-runner'
    shutil.copy2(binary, runner)
    updates = base.parent / '.lidrelay-updates'
    updates.mkdir(mode=0o700)
    (updates / 'claude-release').write_text(json.dumps({
        'time': int(time.time()), 'version': '1.1.0',
        'url': 'https://downloads.claude.ai/claude-code-releases/latest',
    }))
    cli = base.parent / 'claude/versions/1.0.0'
    cli.parent.mkdir(parents=True)
    cli.write_text('#!/bin/sh\ncase "$1" in\n'
                   '  --version) cat "$HOME/version";;\n'
                   '  update) echo update >> "$HOME/calls"; echo 1.1.0 > "$HOME/version";;\n'
                   '  *) exit 1;;\nesac\n')
    cli.chmod(0o700)
    link = home / '.local/bin/claude'
    link.parent.mkdir()
    link.symlink_to(cli)
    (home / 'version').write_text('1.0.0')
    state = updates / 'claude-state'

    def status(**params):
        reply = subprocess.run([runner, 'menu', 'toolchain'], cwd=base, env={'HOME': str(home)},
                               input=json.dumps(dict(action='toolchain', **params)),
                               text=True, capture_output=True, check=True, timeout=15)
        return next(c for c in json.loads(reply.stdout)['cliUpdates'] if c['id'] == 'claude')

    if edition == 'lidrelay-local':
        (updates / 'automatic').write_text('1')
        request = dict(check='periodic')
    else:
        request = dict(update='claude', confirm='claude')
    # The detached worker must outlive the menu command and respect active runs.
    with (updates / 'active').open('w') as active:
        fcntl.flock(active, fcntl.LOCK_SH)
        assert status(**request)['state'] == 'waiting'
        assert not (home / 'calls').exists()
    wait(lambda: state.read_text() in ('failed', 'complete'))
    assert state.read_text() == 'complete'
    assert (home / 'calls').read_text().splitlines() == ['update']
    row = status()
    assert row['version'] == '1.1.0' and not row['available'], row
    print('PASS', edition, 'CLI update after active run')


class RegressionRun:
    def __init__(self, binary, home):
        self.home = home
        self.base = home / '.local/share/lidrelay-local'
        self.results = home / 'LidRelay-Local-Results'
        self.ident = 'dev-20000101-000000-abcdef'
        self.job = self.base / 'runs' / self.ident
        self.job.mkdir(parents=True)
        self.cp = self.job / 'checkpoint.json'
        self.exe = self.base / 'lidrelay-runner'
        shutil.copy2(binary, self.exe)
        tools = home / '.local/bin'
        tools.mkdir(parents=True)
        codex = tools / 'codex'
        codex.write_text('#!' + sys.executable + '\n' + FIXTURE)
        codex.chmod(0o700)
        (home / 'provider').write_text('CODEX')
        (home / 'release').touch()
        shutil.copyfile('runner/tests/streams.json', home / 'streams.json')
        self.env = {'HOME': str(home), 'LANG': 'en_US.UTF-8'}

    def seed(self, **extra):
        state = {
            'version': 1, 'kind': 'agent', 'automatic': True, 'profile': 'economy',
            'task': 'Say hello', 'available_providers': ['CODEX'], 'next': 1,
            'model_policy': {'CODEX': [['default', 'low']] * 4, 'providers': ['CODEX'] * 4},
            'steps': [], 'history': [], 'quota': {}, 'files': {}, 'original': {},
            'finished': False, 'info': {
                'run_id': self.ident, 'status': 'queued', 'stages': [], 'cycle': 1,
                'max_cycles': 8, 'mode': 'agent', 'verification': 'not run',
            },
        }
        state.update(extra)
        self.write(state)
        return state

    def snapshot(self):
        return json.loads(self.cp.read_text())

    def write(self, state):
        self.cp.write_text(json.dumps(state))

    def spawn(self, *args):
        return subprocess.Popen(
            [self.exe, *args], env=self.env, cwd=self.base, text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )

    def command(self, *args, data=None, expected=0):
        with self.spawn(*args) as proc:
            out, err = proc.communicate(data, timeout=12)
            assert proc.returncode == expected, (out, err, self.snapshot()['info'])
            return out

    def settled(self, predicate):
        # Install recovery writes an intermediate checkpoint without worker_pid.
        # Wait for the worker's final checkpoint before reusing this fixture.
        if not predicate(self.snapshot()):
            return False
        with (self.job / 'run.lock').open('a+') as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return False
            state = self.snapshot()
            return 'worker_pid' not in state and predicate(state)

    def ui_resume(self, attempt):
        out = self.command('menu', 'projects', data=json.dumps({
            'action': 'resumeRun', 'thread': self.ident, 'name': attempt,
        }))
        assert json.loads(out) == {}, out

    def calls(self):
        calls = self.home / 'calls'
        return calls.read_text().splitlines() if calls.exists() else []


def test_stale_install(binary, home):
    run = RegressionRun(binary, home)
    token = 'a' * 32
    state = run.seed(
        kind='run', worker_pid=os.getpid(), attempt_id=token,
        installing_items=['formula:fixture'], installing_upgrades={'fixture': '2.0'},
    )
    state['info']['status'] = 'running'
    run.write(state)
    run.command('resume', run.ident, '--attempt', token)
    assert run.snapshot() == state
    with subprocess.Popen([sys.executable, '-c', 'pass'], cwd=home, env=run.env) as dead:
        assert dead.wait(timeout=5) == 0
    state['worker_pid'] = dead.pid
    run.write(state)
    run.command('resume', run.ident, '--attempt', 'b' * 32)
    assert run.snapshot() == state
    run.ui_resume(token)
    wait(lambda: run.settled(lambda s: s.get('pending')))
    recovered = run.snapshot()
    assert recovered['attempt_id'] != token
    assert recovered['info']['status'] == 'awaiting_action'
    assert recovered['pending']['action']['packages'] == ['formula:fixture']
    assert recovered['pending']['action']['upgrades'] == {'fixture': '2.0'}
    assert 'installing_items' not in recovered and not run.calls()
    run.command('resume', run.ident, '--attempt', token)
    assert run.snapshot() == recovered

    # A crash before the installer consumes a grant needs a fresh decision too.
    early = run.seed(kind='run', worker_pid=dead.pid, attempt_id=token,
                     authorized={'tool':'homebrew','packages':['formula:fixture']})
    early['info']['status'] = 'running'
    run.write(early)
    run.ui_resume(token)
    wait(lambda: run.settled(lambda s: s.get('pending')))
    assert run.snapshot()['pending']['action']['packages'] == ['formula:fixture']
    assert not run.snapshot().get('authorized') and not run.calls()

    # A crash after dispatch leaves an uncertain side effect. Resume checks the
    # journal before opening a provider session or executing the command.
    state = run.seed(worker_pid=dead.pid, attempt_id=token, agent_dispatch={'tool': 'shell'})
    state['info']['status'] = 'running'
    run.write(state)
    run.ui_resume(token)
    wait(lambda: run.settled(lambda s: s['finished']))
    assert run.snapshot()['info']['status'] == 'needs_user' and not run.calls()
    print('PASS stale worker, install reapproval, dispatch replay fence')


def test_cached_quota(binary, home):
    run = RegressionRun(binary, home)
    run.seed(auto_wait=1)
    reset = int(time.time()) + 6
    (home / 'quota-reset').write_text(str(reset))
    run.command('menu', 'usage', 'CODEX')
    cached = json.loads((run.base / 'routing.json').read_text())['quota']['CODEX']
    assert cached == [0, reset, reset], cached
    run.command('resume', run.ident, expected=2)
    paused = run.snapshot()
    assert paused['info']['status'] == 'paused_quota' and not run.calls()
    assert paused['info']['wait_deadline'] < reset + 2
    paused['info']['auto_wakes'] = 6
    run.write(paused)
    with run.spawn('resume', run.ident, '--auto-resume', '--max-wait', '30s') as worker:
        try:
            wait(lambda: run.snapshot()['info']['status'] == 'waiting_reset', worker)
            sleeping = run.snapshot()
            assert sleeping['info']['wait_deadline'] >= reset + 2
            assert sleeping['info']['wake_at'] == reset + 2
            assert 'auto_wakes' not in sleeping['info'] and not run.calls()
        finally:
            if worker.poll() is None:
                worker.kill()
            worker.communicate(timeout=5)
    assert run.snapshot()['info']['status'] == 'waiting_reset'
    run.ui_resume(sleeping['attempt_id'])
    wait(lambda: run.snapshot()['attempt_id'] != sleeping['attempt_id'])
    wait(lambda: run.settled(lambda s: s['finished']))
    done = run.snapshot()
    assert done['info']['wait_deadline'] == sleeping['info']['wait_deadline']
    assert done['info']['auto_wakes'] == 1 and 'wake_at' not in done['info']
    assert run.calls() == ['CODEX']
    print('PASS cached quota, extended wait, crash during reset wait')


def test_publication(binary, home, legacy):
    run = RegressionRun(binary, home)
    draft = '{"title":"Fixture","sections":[]}'
    artifact = b'Fixture document\n'
    render = 'render-' + '1' * 16
    (run.job / render).mkdir()
    (run.job / render / 'document.txt').write_bytes(artifact)
    state = run.seed(
        kind='document', next=4, document_formats=['txt'],
        files={'document.json': draft},
        rendered={'dir': {'Unix': list(render.encode())} if legacy else render, 'digest': hashlib.sha256(draft.encode()).hexdigest()},
    )
    state['info'].update(
        mode='document', verification='passed: fixture',
        artifacts={'document.txt': hashlib.sha256(artifact).hexdigest()},
    )
    run.results.write_text('temporarily unavailable')
    if legacy:
        state['finished'] = True
        state['info'].update(status='failed', error='previous publication failed')
        run.write(state)
    else:
        run.write(state)
        run.command('resume', run.ident, expected=2)
        state = run.snapshot()
        assert state['info']['status'] == 'failed' and not state['finished']
        assert 'pipeline_publication' in state
        run.command('resume', run.ident, expected=2)
    run.results.unlink()
    run.results.mkdir()
    run.command('resume', run.ident)
    done = run.snapshot()
    result = run.results / run.ident
    assert done['finished'] and done['info']['status'] == 'review_required'
    assert 'pipeline_publication' not in done and 'error' not in done['info']
    assert (result / 'document.txt').read_bytes() == artifact
    assert (result / 'changes/document.json').read_text() == draft
    manifest = result / 'run.json'
    committed = (manifest.stat().st_ino, manifest.read_bytes())
    # Restore the pre-commit checkpoint to model a crash after the atomic rename.
    run.write(state)
    run.command('resume', run.ident)
    assert run.snapshot()['finished'] and not run.calls()
    assert (manifest.stat().st_ino, manifest.read_bytes()) == committed
    assert list(run.results.iterdir()) == [result]
    done = run.snapshot()
    run.command('resume', run.ident)
    assert run.snapshot() == done
    print('PASS', 'legacy' if legacy else 'new', 'pipeline publication recovery')


def test(binary, home, edition, key, index):
    base = home/'.local/share'/edition
    tools = home/'.local/bin'
    (home/("LidRelay-Results" if edition=="lidrelay" else "LidRelay-Local-Results")).mkdir(parents=True)
    tools.mkdir(parents=True)
    exe = base/'lidrelay-runner'
    ident=f'dev-20000101-00000{index}-abcdef'
    path=base/'runs'/ident
    path.mkdir(parents=True)
    shutil.copy2(binary,exe)
    for name in ['agy','codex','claude']:
        cli=tools/name
        cli.write_text('#!'+sys.executable+'\n'+FIXTURE)
        cli.chmod(0o700)
    (home/'provider').write_text(key)
    shutil.copyfile('runner/tests/streams.json',home/'streams.json')
    (base/'projects.json').write_text(json.dumps({'folders':{},'threads':{ident:{'folder':'','title':'test','pinned':False}},'runs':{ident:ident}}))
    policy={k:[['default','low']]*4 for k in ['CLAUDE','CODEX','ANTIGRAVITY']}
    policy['providers']=[key]*4
    state={'version':1,'automatic':True,'profile':'economy','model_policy':policy,'kind':'agent','project':'자율 실행',
           'task':'Say hello','files':{},'original':{},'next':1,'steps':[],'history':[],'quota':{},'finished':False,
           'info':{'run_id':ident,'status':'queued','stages':[],'started_utc':'2000-01-01T00:00:00Z',
                   'mode':'agent','cycle':1,'max_cycles':8,'verification':'not run','model_profile':'economy'}}
    cp=path/'checkpoint.json'
    cp.write_text(json.dumps(state))
    env={'HOME':str(home),'LANG':'en_US.UTF-8','PATH':str(tools)+':/usr/bin:/bin'}
    def spawn(*args):
        return subprocess.Popen([exe,*args],env=env,cwd=base,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    def menu(mode,data=None):
        with spawn('menu',mode) as p:
            out,err=p.communicate(json.dumps(data),timeout=10)
            assert p.returncode==0,err
            return json.loads(out)
    def stop(token):
        return menu('projects',dict(action='stopRun',thread=ident,name=token))
    def snapshot():
        return json.loads(cp.read_text())
    def partial():
        return any('完' in f.read_text() or '완' in f.read_text() for f in path.glob('agent-*.out'))
    proc=spawn('resume',ident)
    try:
        try: wait(partial,proc)
        except AssertionError:
            print(key,snapshot()["info"],list(path.iterdir()))
            raise
        attempt=snapshot()['attempt_id']
        with spawn('menu','stream',ident) as wire:
            try:
                import select
                assert select.select([wire.stdout],[],[],4)[0]
                frame=json.loads(wire.stdout.readline())
                assert frame=={'replace':'완'},frame
            finally:
                wire.terminate()
        assert menu('projects',dict(action='timeline',thread=ident))['turns'][-1]['streamText']=='완'
        assert 'error' in stop('0'*32)
        crashed = edition == 'lidrelay-local' and key == 'CODEX'
        if crashed:
            proc.kill()
            proc.wait(timeout=8)
            assert snapshot()['info']['status'] == 'running'
            # The record still says running. The last request of the app must not wait for the dead worker.
            with spawn('menu','stream',ident,'live') as dead:
                dead.communicate(timeout=8)
                assert dead.returncode == 0
            (home/'release').touch()
            assert menu('projects', dict(action='resumeRun', thread=ident, name=attempt)) == {}
            wait(lambda: snapshot()['finished'] and 'worker_pid' not in snapshot())
            assert snapshot()['info']['stages'][0]['status'] == 'interrupted'
        else:
            assert stop(attempt)=={}
            proc.wait(timeout=8)
            assert snapshot()['info']['status']=='interrupted',snapshot()['info']
            (home/'release').touch()
            with spawn('resume',ident,'--attempt',attempt) as resumed:
                out,err=resumed.communicate(timeout=12)
                assert resumed.returncode==0,(err,snapshot()['info'])
        final=snapshot()
        assert final['finished'] and final['attempt_id']!=attempt,final['info']
        assert '완료' in menu('projects',dict(action='timeline',thread=ident))['turns'][-1]['answer'],final['info']
        with spawn('menu','stream',ident,'live') as ended:
            out,err=ended.communicate(timeout=8)
            assert ended.returncode==0,err
            frame=json.loads(out.splitlines()[0])['workspace']
            assert len(out.splitlines())==1 and frame['attempt']==final['attempt_id'],out
        with spawn('resume',ident,'--attempt',attempt) as stale:
            stale.communicate(timeout=5)
        assert (home/'calls').read_text().splitlines()==[key,key]
        # A scheduled request becomes a normal job. This HOME is not the account's, so nothing is registered with macOS.
        rule=dict(text='Say hello',profile='economy',kind='hours',every=1,folder='')
        made=menu('projects',dict(action='scheduleSave',rule=json.dumps(rule)))
        assert made['background'] is False,made
        item=made['schedules'][0]['id']
        assert 'error' not in menu('projects',dict(action='scheduleRun',item=item))
        def ran():
            last=menu('projects',dict(action='schedules'))['schedules'][0].get('last') or {}
            if not last.get('run'):
                assert last.get('state')!='error',last
                return False
            return json.loads((base/'runs'/last['run']/'checkpoint.json').read_text())['finished']
        wait(ran)
        last=menu('projects',dict(action='schedules'))['schedules'][0]
        assert last['enabled'] and last['last']['state']=='sent',last
        assert json.loads((base/'runs'/last['last']['run']/'checkpoint.json').read_text())['permission']['mode']=='manual'
        assert menu('projects',dict(action='scheduleRemove',item=item))['schedules']==[]
        print('PASS',edition,key,'stream, crash' if crashed else 'stream, stop',
              'resume, final answer, stale request')
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)

def test_plan_handoff(binary, home, edition):
    """Reject a mixed proposal atomically and proceed without another planning call."""
    home.mkdir(parents=True)
    for name in ("LidRelay-Results","LidRelay-Local-Results"):(home/name).mkdir(mode=0o700)
    base=home/'.local/share'/edition
    base.mkdir(parents=True)
    shutil.copy2(binary,base/'lidrelay-runner')
    tools=home/'.local/bin'
    tools.mkdir()
    cli=tools/'claude'
    cli.write_text('#!'+sys.executable+'''
import json,sys
payload=sys.stdin.read()


if "Implement the requested change" in payload:
    a={"summary":"Implementation","files":{"result.py":"print(42)"}}
elif "Give a final decision" in payload:
    a={"summary":"Testing","approve":True,"action":"accept","fixes":[],"remaining":[],"files":{},"goalEvidence":["print(42)"]}
else:
    a={"summary":"Plan","files":{"bad.ipynb":"NO","also.py":"NO"}}
print(json.dumps({"type":"result","result":json.dumps(a)}))
''')
    cli.chmod(0o700)
    ident='dev-20250101-120000-abcdef'
    job=base/'runs'/ident
    job.mkdir(parents=True)
    files={'data/input.csv':'0,1,2\n'*15000,'main.py':'print(1)'}
    state={'version':1,'automatic':True,'profile':'balanced','model_policy':{'CLAUDE':[['default','low']]*4,'providers':['CLAUDE']*4},'kind':'run','project':'fixture','available_providers':['CLAUDE'],
    'task':'Write result.py to print 42',
    # Only goal jobs still begin with a planner. runner_lean.py covers the others.
    'mission':{'limit':4,'used':0,'deadline':int(time.time())+600,'items':[{'title':'Print 42'}]},'files':files,'original':files,'next':0,'steps':[],'history':[],'quota':{},'finished':False,'scopes':[],
    'info':{'run_id':ident,'status':'queued','stages':[],'started_utc':'2025-01-01T00:00:00Z','mode':'run','cycle':1,'max_cycles':1,'verification':'not run','model_profile':'balanced'}}
    cp=job/'checkpoint.json'
    cp.write_text(json.dumps(state))
    env={'HOME':str(home),'LANG':'en_US.UTF-8','PATH':str(tools)+':/usr/bin:/bin'}
    r=subprocess.run([base/'lidrelay-runner','resume',ident],env=env,cwd=base,text=True,capture_output=True,timeout=55)
    j=json.loads(cp.read_text())
    names=[a['stage'] for a in j['info']['stages']]
    assert r.returncode==0,(r.returncode,r.stderr[:150],names)
    assert j['files'].get('result.py')=='print(42)' and 'also.py' not in j['files'] and 'bad.ipynb' not in j['files']
    assert all(j['files'].get(k)==v for k,v in files.items())
    assert names[:2]==['claude-plan-code','codex-implement'] and names.count('claude-plan-code')==1


if __name__=='__main__':
    binary = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=Path.cwd()) as td:
        root = Path(td).resolve()
        for variant in ['lidrelay','lidrelay-local']:
            test_plan_handoff(binary,root/variant/'handoff',variant)
            test_cli_update(binary,root/variant/'update',variant)
            for i,name in enumerate(['CLAUDE','CODEX','ANTIGRAVITY']):
                test(binary,root/variant/name,variant,name,i)
        test_stale_install(binary, root / 'stale-install')
        test_cached_quota(binary, root / 'cached-quota')
        test_publication(binary, root / 'publication', legacy=False)
        test_publication(binary, root / 'publication-legacy', legacy=True)
