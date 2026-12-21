import io
import tempfile
import unittest
import zipfile
from pathlib import Path

import audit


class AuditTests(unittest.TestCase):
    def test_unsafe_names(self):
        for names in [['../bad'], ['C:/bad'], ['a\\b'], ['CON.txt'], ['a.'], ['A', 'a'], ['a', 'a/b']]:
            with self.subTest(names=names):
                buf = io.BytesIO()
                with zipfile.ZipFile(buf, 'w') as z:
                    for name in names:
                        z.writestr(name, b'x')
                with zipfile.ZipFile(buf) as z, self.assertRaises(ValueError):
                    audit.names(z)

    def test_symlink(self):
        buf = io.BytesIO()
        info = zipfile.ZipInfo('link')
        info.create_system = 3
        info.external_attr = 0o120777 << 16
        with zipfile.ZipFile(buf, 'w') as z:
            z.writestr(info, b'x')
        with zipfile.ZipFile(buf) as z, self.assertRaises(ValueError):
            audit.names(z)

    def test_bad_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'a.zip'
            path.write_bytes(b'not an archive')
            with self.assertRaisesRegex(ValueError, 'digest mismatch'):
                audit.audit(path, '0'*40, '0'*64)

    def test_bad_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'a.zip'
            with zipfile.ZipFile(path, 'w') as z:
                z.writestr('MANIFEST.json', '{"schema":2,"source":"different"}')
            with self.assertRaisesRegex(ValueError, 'identity'):
                audit.audit(path, '0'*40, audit.sha(path.read_bytes()))


if __name__ == '__main__':
    unittest.main()
