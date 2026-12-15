"""Exercise the installed CLI bridge and renderer with synthetic input and offline CLIs."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

FAKE = r'''
import json,sys
from pathlib import Path

root=Path.home()
name=Path(sys.argv[0]).name
if '-p' not in sys.argv: sys.exit(2)
mode=(root/'scenario').read_text()
log=root/'requests'
prior=log.read_text().splitlines() if log.exists() else []
with log.open('a') as out:print(name,file=out)
if mode=='permission':
    action={'tool':'github','method':'GET','path':'user','body':{},'summary':'계정 확인'}
elif mode=='shell' and not prior:
    action={'tool':'shell','command':'printf "id,total\\n1,42\\n" > totals.csv','summary':'합계 계산'}
elif mode=='shell' and len(prior)==1:
    action={'tool':'finish','summary':'총합은 42입니다.','files':['totals.csv']}
elif mode=='shell':
    action=dict(review_ok=True,checks=['CSV contains one row with value 42'],remaining=[],advisory=[])
else:
    action={'tool':'answer','summary':'간단한 답변입니다.'}
msg=json.dumps(action,ensure_ascii=False)
if name=='agy':
    print(json.dumps({'event':'result','result':{'status':'SUCCESS','response':msg}}))
else:
    print(json.dumps({'type':'result','result':msg}))
'''

def test(home,edition,scenario):
    base=home/'.local/share'/edition
    base.mkdir(parents=True)
    bin_dir=home/'.local/bin'
    bin_dir.mkdir()
    result_root=home/('LidRelay-Local-Results' if edition=='lidrelay-local' else 'LidRelay-Results')
    result_root.mkdir()
    (base/'runs').mkdir()
    for path in Path.cwd().glob('*.py'):
        shutil.copyfile(path,base/path.name)
    python=base/'doc-runtime/bin/python'
    python.parent.mkdir(parents=True)
    python.symlink_to(sys.executable)
    shutil.copyfile(Path(sys.prefix)/"pyvenv.cfg", python.parent.parent/"pyvenv.cfg")
    (python.parent.parent/"lib").symlink_to(Path(sys.prefix)/"lib")
    (home/'scenario').write_text(scenario)
    for name in ['agy','codex','claude']:
        fake=bin_dir/name
        fake.write_text('#!'+sys.executable+'\n'+FAKE)
        fake.chmod(0o700)
    cli=base/'lidrelay-runner'
    shutil.copy2(sys.argv[1],cli)
    models=json.loads(Path('models.example.json').read_text())
    models['economy']['providers']=['CLAUDE','CLAUDE','ANTIGRAVITY','CLAUDE']
    (base/'models.json').write_text(json.dumps(models))
    env={'HOME':str(home),'LANG':'en_US.UTF-8','PATH':'/usr/bin:/bin'}
    def send(args,data):
        reply=subprocess.run(args,cwd=base,input=data,env=env,timeout=20,capture_output=True)
        assert reply.returncode==0,reply.stderr[:400]
        return json.loads(reply.stdout)
    req=dict(text={'direct':'안녕','permission':'GitHub 사용자 정보 확인','shell':'totals.csv 파일로 합계를 저장해줘'}[scenario],
        requestID='b'*32,format='auto',profile='economy',permission='manual',files=[])
    if scenario=='shell':
        req['files']=[dict(name='amounts.py',bytes=9)]
    packet=b'MP2 '+json.dumps(req).encode()+b'\n'+(b'amount=42' if req['files'] else b'')
    sub=[python,'-I','-B','menu-submit.py']
    reply=send(sub,packet)
    assert reply.get('id'),reply
    ident=reply['id']
    assert send(sub,packet)['id']==ident
    path=base/'runs'/ident/'checkpoint.json'
    for _ in range(250):
        state=json.loads(path.read_text())
        if state['info']['status'] not in ('queued','running'):break
        time.sleep(.08)
    info=state['info']
    def menu(mode,**fields):
        return send([cli,'menu',mode],json.dumps(fields).encode())
    def diagnostic():
        return (info.get('status'),info.get('error'),info.get('agent_summary','')[:200],state.get('steps',[])[:2])
    if scenario=='permission':
        assert info['status']=='awaiting_action',diagnostic()
        data=dict(action='deny',id=ident,text=state['pending']['nonce'])
        assert menu('action',**data)['ok']
        assert 'error' in menu('action',**data)
        assert not json.loads(path.read_text()).get('pending')
    elif scenario=='shell':
        assert state['finished'] and len(state['steps'])==1,diagnostic()
        assert state['steps'][0]['result']['exit']==0,diagnostic()
        assert info.get('independent_review') is True,diagnostic()
        assert len(info['changes'])==1,diagnostic()
        outputs=list(result_root.rglob('totals.csv'))
        assert len(outputs)==1 and outputs[0].read_bytes()==b'id,total\n1,42\n',outputs
    else:
        assert state['finished'] and '간단한 답변' in info['agent_summary'],diagnostic()
    assert menu('projects',action='timeline',thread=ident)['turns'][-1]['id']==ident
    print('PASS',edition,scenario,flush=True)

with tempfile.TemporaryDirectory() as tmp:
    for variant in ['lidrelay','lidrelay-local']:
        for mode in ['direct','permission','shell']:
            test(Path(tmp).resolve()/variant/mode,variant,mode)
