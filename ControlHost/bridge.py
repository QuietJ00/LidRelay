"""One SSH session to one local-only, per-session macOS helper."""
import ctypes, plistlib, select, time
import fcntl, hashlib, json, os, pathlib, socket, struct, subprocess, sys, tempfile
P = pathlib.Path


def status(code):
    data = b'\0' + code.encode()
    sys.stdout.buffer.write(struct.pack('>I',len(data))+data)
    sys.stdout.buffer.flush()

def stop(code):
    status(code)
    raise SystemExit(1)

def locked():
    if os.stat('/dev/console').st_uid != os.getuid():
        stop('console')
    root = plistlib.loads(subprocess.check_output(['/usr/sbin/ioreg','-n','Root','-d1','-a'],timeout=3))
    return any(s.get('kCGSSessionOnConsoleKey') and s.get('CGSSessionScreenIsLocked')
               for s in root.get('IOConsoleUsers',[]))

def run(*cmd):
    subprocess.run(cmd,check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)

# Version of the permission-bearing component, independent of client builds.
CONTROL_REVISION = 2

def retained(app):
    if not app.exists(): return False
    if app.is_symlink() or app.stat().st_uid != os.getuid(): stop('install')
    run('/usr/bin/codesign','--verify','--deep','--strict',app)
    meta = plistlib.loads((app/'Contents/Info.plist').read_bytes())
    if meta.get('CFBundleIdentifier') != 'org.lidrelay.maccontrol': stop('install')
    revision = meta.get('LidRelayControlRevision')
    if revision is None:
        return False
    if type(revision) is not int or revision > CONTROL_REVISION: stop('install')
    return revision == CONTROL_REVISION

def display_key():
    cg = ctypes.CDLL('/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics')
    d = cg.CGMainDisplayID()
    return d, cg.CGDisplayPixelsWide(d), cg.CGDisplayPixelsHigh(d)

def forward(buffer, chunk):
    # A lock/display event may arrive between arbitrary socket fragments.
    buffer.extend(chunk)
    while len(buffer) >= 4:
        size = int.from_bytes(buffer[:4], "big")
        if not 1 <= size <= 8388608:
            stop("invalid")
        if len(buffer) < size+4:
            return
        sys.stdout.buffer.write(buffer[:size+4])
        sys.stdout.buffer.flush()
        del buffer[:size+4]

def main():
    if os.stat('/dev/console').st_uid != os.getuid():
        stop('console')
    home = P.home() / 'Library/Application Support/LidRelay/Control'
    home.mkdir(parents=True,exist_ok=True,mode=0o700)
    if home.is_symlink() or home.stat().st_uid != os.getuid():
        stop('install')
    guard = (home/'lock').open('a')
    try: fcntl.flock(guard,fcntl.LOCK_EX|fcntl.LOCK_NB)
    except BlockingIOError: stop('busy')
    stream = sys.stdin.buffer.raw
    info = json.loads(stream.readline(8192))
    if not 0 < info['size'] < 8*1024*1024: stop('install')
    blob = bytearray()
    while len(blob) < info['size']:
        chunk = stream.read(info['size']-len(blob))
        if not chunk: stop('install')
        blob.extend(chunk)
    sha = hashlib.sha256(blob).hexdigest()
    if sha != info['sha']: stop('install')
    if not info.get('test'):
        if locked():
            status('locked')
            while locked():
                if select.select([stream],[],[],2)[0]: return
            status('starting')
        # Keep only the display awake for this SSH session. Never unlock the Mac.
        subprocess.Popen(['/usr/bin/caffeinate','-d','-w',str(os.getpid())],
                         stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        run('/usr/bin/caffeinate','-u','-t','1')
    name = 'LidRelay Control.app'
    app = home/name
    stamp = home/'sha'
    if not retained(app):
        with tempfile.TemporaryDirectory(dir=home) as d:
            path = P(d)
            (path/'app.zip').write_bytes(blob)
            run('/usr/bin/ditto','-x','-k',path/'app.zip',path)
            if not retained(path/name): stop('install')
            if app.exists(): app.rename(path/'previous')
            try: (path/name).rename(app)
            except Exception:
                if (path/'previous').exists(): (path/'previous').rename(app)
                raise
            stamp.write_text(sha)
    run('/usr/bin/codesign','--verify','--deep','--strict',app)
    (home/'selection.json').write_text(json.dumps(info.get('selection',{})))
    with tempfile.TemporaryDirectory(prefix='lr-',dir='/tmp') as d, socket.socket(socket.AF_UNIX) as server:
        link = d+'/link'
        server.bind(link)
        server.listen(1)
        server.settimeout(12)
        display = None if info.get('test') else display_key()
        run('/usr/bin/open','-n',app,'--args',link,'test' if info.get('test') is True else 'desktop')
        with server.accept()[0] as conn:
            check = time.monotonic()+2
            buffer = bytearray()
            while True:
                if time.monotonic() >= check and not info.get('test'):
                    if locked(): stop('locked')
                    if display_key() != display: stop('display')
                    check = time.monotonic()+2
                readable = select.select([conn, stream],[],[],2)[0]
                if stream in readable:
                    command = stream.read(8192)
                    if not command: return
                    conn.sendall(command)
                if conn not in readable: continue
                chunk = conn.recv(65536)
                if not chunk: return
                forward(buffer, chunk)

if __name__ == '__main__':
    os.umask(0o077)
    try: main()
    except Exception: stop('install')
