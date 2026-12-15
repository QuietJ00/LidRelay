"""No user credentials or network. Drive both installed layouts as a client would."""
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
if 'app-server' not in sys.argv and '-p' not in sys.argv: sys.exit(1)
root=Path.home()
if key!=(root/'provider').read_text(): sys.exit(1)
with open(root/'calls','a') as out:print(key,file=out)
if key=='CODEX':
    assert read()['method']=='initialize'
    emit({'id':1,'result':{}})
    assert read()['method']=='initialized'
    start=read()['params']
    assert start['ephemeral'] and start['approvalPolicy']=='never' and start['sandbox']=='read-only'
    emit({'id':2,'result':{'thread':{'id':'t'},'approvalPolicy':'never','sandbox':{'type':'readOnly','networkAccess':False}}})
    assert read()['method']=='turn/start'
    emit({'id':3,'result':{'turn':{'id':'u'}}})
events=json.loads((root/'streams.json').read_text())
for event in next(case['events'] for case in events if case['provider']==key):
    emit(event)
    if '완' in str(event) and '료' not in str(event):
        for _ in range(120):
            if (root/'release').exists():break
            time.sleep(.1)
        else:sys.exit(3)
'''

def wait(predicate, process, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        if process.poll() is not None:
            raise AssertionError((process.returncode,process.stderr.read()[:400]))
        time.sleep(.04)
    raise AssertionError('Timeout')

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
        with spawn('resume',ident,'--attempt',attempt) as stale:
            stale.communicate(timeout=5)
        assert (home/'calls').read_text().splitlines()==[key,key]
        print('PASS',edition,key,'stream, stop, resume, final answer, stale request')
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as td:
        for variant in ['lidrelay','lidrelay-local']:
            for i,name in enumerate(['CLAUDE','CODEX','ANTIGRAVITY']):
                test(Path(sys.argv[1]).resolve(),Path(td).resolve()/variant/name,variant,name,i)
