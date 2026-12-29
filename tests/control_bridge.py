"""Exercise the remote Mac lock check without touching any real desktop."""
import io, runpy, tempfile
import os
import plistlib
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

scope = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'ControlHost' / 'bridge.py'))

class ControlTests(unittest.TestCase):
    def test_reuse(self):
        with tempfile.TemporaryDirectory() as d, patch('subprocess.run') as verify:
            app = Path(d)
            (app/'Contents').mkdir()
            info = app/'Contents/Info.plist'
            meta = dict(CFBundleIdentifier='org.lidrelay.maccontrol',
                        CFBundleShortVersionString='16.4.3',CFBundleVersion='117')
            for version,expected in [(None,False),(0,False),(1,False),(2,True)]:
                if version is not None: meta['LidRelayControlRevision'] = version
                info.write_bytes(plistlib.dumps(meta))
                self.assertEqual(scope['retained'](app),expected)
            self.assertEqual(verify.call_count,4)
            verify.side_effect = OSError()
            with self.assertRaises(OSError): scope['retained'](app)

    def test_lock_drops_partial_picture(self):
        out = io.BytesIO()
        frame = bytes.fromhex("0000000401123456")
        with patch("sys.stdout",SimpleNamespace(buffer=out)), self.assertRaises(SystemExit):
            buffer = bytearray()
            scope["forward"](buffer,frame[:3])
            scope["forward"](buffer,frame[3:]+frame[:6])
            scope["stop"]("locked")
        self.assertEqual(out.getvalue(),frame+bytes.fromhex("0000000700")+b"locked")

    def test_console(self):
        for console, locked, expected in [(True,True,True),(True,False,False),(False,True,False)]:
            data = plistlib.dumps({'IOConsoleUsers':[{
                'kCGSSessionOnConsoleKey':console, 'CGSSessionScreenIsLocked':locked}]})
            with patch('os.stat',return_value=SimpleNamespace(st_uid=os.getuid())), \
                 patch('subprocess.check_output',return_value=data):
                self.assertEqual(scope['locked'](), expected)

    def test_switch_user(self):
        out = io.BytesIO()
        with patch('os.stat',return_value=SimpleNamespace(st_uid=os.getuid()+1)), \
             patch('sys.stdout', SimpleNamespace(buffer=out)), self.assertRaises(SystemExit):
            scope['locked']()
        self.assertEqual(out.getvalue(), b'\x00\x00\x00\x08\x00console')

if __name__ == '__main__':
    unittest.main()
