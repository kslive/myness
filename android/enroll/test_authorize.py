from pathlib import Path
import tempfile
import json
import unittest

from authorize import register, identifier


class TestPairing(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.host = identifier("a" * 64)
        self.device = "d" * 64
        self.original = [{"key": "c" * 64, "label": "Mac", "other": 12}]
        self.file = self.root / "machines.json"
        beacon = self.root / "bonjour-id"
        beacon.write_text(self.host)
        beacon.chmod(0o600)
        self.file.write_text(json.dumps(self.original))
        self.file.chmod(0o600)

    def test_only_selected_device_once(self):
        self.assertEqual(register(self.root, self.host), "verified")
        self.assertEqual(register(self.root, self.host, self.device), "registered")
        self.assertEqual(register(self.root, self.host, self.device), "already trusted")
        saved = json.loads(self.file.read_bytes())
        self.assertEqual(saved[:-1], self.original)
        self.assertEqual(saved[-1]["key"], self.device)
        self.assertEqual(saved[-1]["id"], identifier(self.device))
        self.assertEqual(self.file.stat().st_mode & 0o777, 0o600)

    def test_mismatch_and_invalid_material_leave_list_intact(self):
        for addr, value in [(identifier("7" * 64), self.device),
                            (self.host, "xx"), (self.host, "0" * 64),
                            (self.host, "a" * 64)]:
            with self.assertRaises(ValueError):
                register(self.root, addr, value)
        self.assertEqual(json.loads(self.file.read_bytes()), self.original)

    def test_unsafe_permissions(self):
        self.file.chmod(0o644)
        with self.assertRaises(ValueError):
            register(self.root, self.host, self.device)
        self.assertEqual(json.loads(self.file.read_bytes()), self.original)
