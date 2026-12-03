"""Verify isolation arguments without executing mount or installer operations."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class InstallerNamespaceTests(unittest.TestCase):
    def check_mode(self, uid):
        with tempfile.TemporaryDirectory(prefix='iolit-namespace-test-') as folder:
            folder = Path(folder)
            log = folder / 'commands.jsonl'
            (folder / 'id').write_text('#!/bin/sh\nprintf "%s\\n" "$IOLIT_TEST_UID"\n')
            (folder / 'unshare').write_text('''#!/usr/bin/env python3
import json, os, sys
with open(os.environ['IOLIT_TEST_LOG'], 'a') as log:
    log.write(json.dumps({'args': sys.argv[1:], 'manager': os.environ['IOLIT_MANAGER'], 'body': sys.stdin.read()}) + '\\n')
''')
            for name in ['id', 'unshare']:
                (folder / name).chmod(0o755)
            env = dict(os.environ, PATH=str(folder) + os.pathsep + os.environ['PATH'],
                       IOLIT_TEST_UID=str(uid), IOLIT_TEST_LOG=str(log))
            subprocess.run(['sh', 'scripts/check_linux_installer.sh'], cwd=ROOT, env=env,
                           capture_output=True, text=True, timeout=20, check=True)
            records = [json.loads(line) for line in log.read_text().splitlines()]
        self.assertEqual([r['manager'] for r in records], ['systemd', 'openrc', 'runit'])
        for record in records:
            args = record['args']
            for flag in ['--mount', '--pid', '--fork', '--kill-child', '--mount-proc', '--net']:
                self.assertIn(flag, args)
            self.assertEqual(args[args.index('--propagation') + 1], 'private')
            self.assertEqual('--user' in args, uid != 0)
            self.assertEqual('--map-root-user' in args, uid != 0)
            # Both modes still receive all upgrade/rollback/uninstall cases.
            for scenario in ['first/install.sh', 'second/install.sh', 'broken/install.sh',
                             'interrupted/install.sh', '--uninstall --purge']:
                self.assertIn(scenario, record['body'])

    def test_root_uses_isolation_without_writing_a_uid_map(self):
        self.check_mode(0)

    def test_regular_user_keeps_user_namespace_mapping(self):
        self.check_mode(1000)


if __name__ == '__main__':
    unittest.main()
