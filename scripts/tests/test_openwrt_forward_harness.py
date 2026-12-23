"""Exercise the host harness without SSH, QEMU or changing real lab snapshots."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


def snapshot(sequence=760, port=4255):
    return (f'table inet iolit {{\n comment "iolit:test-generation"\n'
            f' tcp dport 443 counter packets {sequence} bytes 100 queue num 200\n}}\n'
            f'=== NFQUEUE ===\n 200 {port} 0 2 65531 0 0 {sequence} 1\n')


class ForwardHarnessTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'scripts').mkdir()
        shutil.copy(ROOT / 'scripts/check_openwrt_forward.sh', self.root / 'scripts')
        self.fixture = self.root / 'fixture'
        self.fixture.write_text(snapshot())
        bindir = self.root / 'bin'
        bindir.mkdir()
        ssh = bindir / 'ssh'
        ssh.write_text('#!/bin/sh\ncase "$*" in *"nft list table"*) cat "$IOLIT_VM_TEST_SNAPSHOT" ;; *) exit 0 ;; esac\n')
        ssh.chmod(0o755)
        self.env = dict(os.environ, PATH=f'{bindir}:{os.environ["PATH"]}',
                        IOLIT_VM_TEST_SNAPSHOT=str(self.fixture))

    def run_mode(self, mode):
        return subprocess.run(['sh', str(self.root / 'scripts/check_openwrt_forward.sh'), mode],
                              env=self.env, text=True, capture_output=True)

    def baseline(self):
        result = self.run_mode('baseline')
        self.assertEqual(result.returncode, 0, result.stderr)
        saved = self.root / 'work/openwrt-vm/forward-baseline.txt'
        self.assertEqual(saved.read_text(), self.fixture.read_text())

    def test_baseline_does_not_copy_onto_itself(self):
        self.baseline()

    def test_unchanged_counters_are_not_a_success(self):
        self.baseline()
        result = self.run_mode('stats')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('No packets reached', result.stderr)

    def test_new_engine_cannot_be_compared_to_old_baseline(self):
        self.baseline()
        self.fixture.write_text(snapshot(764, port=5000))
        result = self.run_mode('stats')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('engine restarted', result.stderr)

    def test_counter_growth_with_no_drops_passes(self):
        self.baseline()
        self.fixture.write_text(snapshot(764))
        result = self.run_mode('stats')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('delta 4', result.stdout)


if __name__ == '__main__':
    unittest.main()
