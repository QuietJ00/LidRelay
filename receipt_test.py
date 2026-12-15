import json,subprocess,tempfile,shutil,concurrent.futures,sys
from pathlib import Path
with tempfile.TemporaryDirectory() as td:
 p=Path(td)
 for f in ['menu-submit.py','receipts.py','studio_library.py']:shutil.copy(f,p)
 (p/'lidrelay-runner').write_text("#!/bin/sh\necho 1 >> \"$(dirname \"$0\")/launches\"\nsleep 0.2\necho RUN_ID dev-20000101-000000-abcdef\n")
 (p/'lidrelay-runner').chmod(0o700)
 def send(data,blob=b''):
    r=subprocess.run([sys.executable,'-I','-B',str(p/'menu-submit.py')],input=b'MP2 '+json.dumps(data).encode()+b'\n'+blob,capture_output=True,check=True)
    return json.loads(r.stdout)
 key='a'*32
 req=dict(requestID=key,text='합성 자료',format='auto',profile='deep',files=[dict(name='A.txt',bytes=3)])
 probe=dict(format='receipt',requestID=key)
 assert send(probe)['state']=='absent'
 assert not (p/'launches').exists()
 with concurrent.futures.ThreadPoolExecutor(5) as pool:
    replies=list(pool.map(lambda _:send(req,b'abc'),range(5)))
 assert len({r['id'] for r in replies})==1 and (p/'launches').read_text()=='1\n'
 assert send(probe)['id']==replies[0]['id']
 assert 'id' not in send(req,b'xyz') and 'id' not in send(dict(req,text='다른 작업'),b'abc')
 assert 'id' not in send(dict(probe,requestID='../invalid'))
 assert (p/'launches').read_text()=='1\n'
 print('PASS: 5 deliveries = 1 launch, probe after lost response, changed payload, traversal')
